//! Paper formats, margins and title blocks of drawing sheets (RFC 0017 §1 and §3): the
//! built-in ones and those of the project's environment.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use core_bim::{Margins, Model, Paper};
use environment_files::SheetLayout;
use environment_files::title_block::TitleBlock;
use serde::Deserialize;

/// The id of a sheet of any other size.
pub const CUSTOM: &str = "custom";
/// Sides of a custom sheet (mm).
pub const SIDES: std::ops::RangeInclusive<f64> = 100.0..=5000.0;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Format {
    pub id: String,
    pub title: String,
    pub series: String,
    /// Portrait (mm).
    pub size: [f64; 2],
    #[serde(default)]
    margins: Option<Margins>,
    /// Portrait unless asked otherwise.
    #[serde(default)]
    pub portrait: bool,
    #[serde(default)]
    reference_grid: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Series {
    pub title: String,
    pub margins: Margins,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    series: BTreeMap<String, Series>,
    format: Vec<Format>,
}

fn file() -> &'static File {
    static FILE: OnceLock<File> = OnceLock::new();
    FILE.get_or_init(|| {
        toml::from_str(include_str!("../sheet-formats.toml")).expect("the built-in formats read")
    })
}

/// The formats, largest first in each series.
pub fn formats() -> &'static [Format] {
    &file().format
}

/// The formats in the order the project's environment lists its series.
pub fn formats_for(model: &Model) -> Vec<&'static Format> {
    let order = &spec(model).series;
    let mut v: Vec<&Format> = formats().iter().collect();
    v.sort_by_key(|f| {
        order
            .iter()
            .position(|s| *s == f.series)
            .unwrap_or(usize::MAX)
    });
    v
}

pub fn format(id: &str) -> Option<&'static Format> {
    formats()
        .iter()
        .find(|f| f.id.eq_ignore_ascii_case(id.trim()))
}

fn spec(model: &Model) -> &'static environment_files::Sheets {
    &environment::workspace::of(model).environment.spec.sheets
}

/// The format and the title block of new sheets: the environment's, or A1 and the corner block
/// when it names one that is not there.
pub fn defaults(model: &Model) -> (&'static Format, String) {
    let s = spec(model);
    let f = format(&s.format)
        .or_else(|| format("A1"))
        .expect("A1 is built in");
    let block = if title_block_text(model, &s.title_block).is_some() {
        s.title_block.clone()
    } else {
        "iso-180".into()
    };
    (f, block)
}

/// Whether the environment says its margins were checked against the region's standard.
pub fn margins_verified(model: &Model) -> bool {
    spec(model).verified
}

/// The standard the project's sheets are laid out by.
pub fn layout(model: &Model) -> SheetLayout {
    spec(model).layout
}

impl Format {
    /// A sheet of this format, with the margins of the project's environment. `portrait: None`
    /// is the format's own orientation.
    pub fn paper(&self, model: &Model, portrait: Option<bool>) -> Paper {
        let [w, h] = self.size;
        let portrait = portrait.unwrap_or(self.portrait);
        let margins = spec(model)
            .margins
            .get(&self.series)
            .map(|m| Margins {
                left: m.left,
                other: m.other,
            })
            .or(self.margins)
            .unwrap_or(file().series[&self.series].margins);
        Paper {
            format: self.id.clone(),
            width: if portrait { w } else { h },
            height: if portrait { h } else { w },
            margins,
            reference_grid: self.series == "iso-a"
                && (self.reference_grid.unwrap_or(true) || layout(model) == SheetLayout::Nbr16752),
        }
    }
}

/// A sheet of any size (mm), with the margins of series A.
pub fn custom(model: &Model, size: [f64; 2]) -> Result<Paper, String> {
    if size.iter().any(|s| !SIDES.contains(s)) {
        return Err(format!(
            "the sides of a custom sheet are from {} to {} mm",
            SIDES.start(),
            SIDES.end()
        ));
    }
    let a1 = format("A1").expect("A1 is built in").paper(model, None);
    Ok(Paper {
        format: CUSTOM.into(),
        width: size[0],
        height: size[1],
        margins: a1.margins,
        reference_grid: false,
    })
}

/// The title blocks of the program.
const BUILT_IN: [&str; 2] = [
    include_str!("../title-blocks/iso-180.toml"),
    include_str!("../title-blocks/arch-strip.toml"),
];

/// The texts of the title blocks of the project's environment, and of the program.
fn installed(model: &Model) -> impl Iterator<Item = &'static str> {
    let env = environment::workspace::of(model).environment;
    let listed = env.spec.libraries.title_blocks.iter();
    listed.filter_map(|f| env.file(f)).chain(BUILT_IN)
}

/// The title blocks a sheet of the project may use, read, with their text: the project's own
/// copies first, then those of its environment and the built-in ones that it has not copied.
pub fn title_blocks(model: &Model) -> Vec<(TitleBlock, String)> {
    let mut out: Vec<(TitleBlock, String)> = vec![];
    let own = model.title_blocks.values().map(|b| b.text.clone());
    for text in own.chain(installed(model).map(String::from)) {
        if let Ok(b) = TitleBlock::parse(&text)
            && !out.iter().any(|(o, _)| o.id == b.id)
        {
            out.push((b, text));
        }
    }
    out
}

/// The text of a title block by id, as [`title_blocks`] finds it.
pub fn title_block_text(model: &Model, id: &str) -> Option<String> {
    title_blocks(model)
        .into_iter()
        .find(|(b, _)| b.id == id)
        .map(|(_, t)| t)
}

/// The installed text of a title block the project has another copy of: what an update would
/// bring.
pub fn title_block_update(model: &Model, id: &str) -> Option<String> {
    let mine = model.title_blocks.get(id)?;
    installed(model)
        .find(|t| TitleBlock::parse(t).is_ok_and(|b| b.id == id))
        .filter(|t| *t != mine.text)
        .map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_both_ways() {
        let m = Model::new("t", "en-US");
        let mm = |id: &str| format(id).unwrap().size;
        assert_eq!(mm("A0"), [841.0, 1189.0]);
        assert_eq!(mm("a4"), [210.0, 297.0]);
        // ARCH to 0.1 mm of the inches
        for (id, inches) in [
            ("ARCH-A", [9.0, 12.0]),
            ("ARCH-B", [12.0, 18.0]),
            ("ARCH-C", [18.0, 24.0]),
            ("ARCH-D", [24.0, 36.0]),
            ("ARCH-E1", [30.0, 42.0]),
            ("ARCH-E", [36.0, 48.0]),
        ] {
            for (mm, inch) in mm(id).iter().zip(inches) {
                assert!((mm - inch * 25.4).abs() < 0.05, "{id}");
            }
        }
        for f in formats() {
            for portrait in [true, false] {
                let p = f.paper(&m, Some(portrait));
                assert_eq!(p.width < p.height, portrait, "{}", f.id);
                let [a, b] = p.frame();
                assert!((p.width - (b[0] - a[0]) - p.margins.left - p.margins.other).abs() < 1e-9);
                assert!((p.height - (b[1] - a[1]) - 2.0 * p.margins.other).abs() < 1e-9);
            }
        }
        let a1 = format("A1").unwrap().paper(&m, None);
        assert_eq!(
            (a1.width, a1.margins.left, a1.reference_grid),
            (841.0, 20.0, true)
        );
        let a4 = format("A4").unwrap().paper(&m, None);
        // NBR 16752 has the grid on A4 too
        assert_eq!((a4.width, a4.reference_grid), (210.0, true));
        let mut eu = Model::new("t", "en-US");
        eu.info.workspace = "europe".into();
        assert!(!format("A4").unwrap().paper(&eu, None).reference_grid);
        assert_eq!(format("ARCH-B").unwrap().paper(&m, None).margins.left, 12.7);
        assert!(custom(&m, [99.0, 500.0]).is_err() && custom(&m, [500.0, f64::NAN]).is_err());
        assert_eq!(custom(&m, [420.0, 1200.0]).unwrap().format, CUSTOM);
    }

    /// The environments' defaults exist, and the built-in blocks read.
    #[test]
    fn the_environments_name_what_exists() {
        for text in BUILT_IN {
            TitleBlock::parse(text).unwrap();
        }
        for w in environment::workspace::all() {
            let mut m = Model::new("t", "en-US");
            m.info.workspace = w.id.into();
            let s = &w.environment.spec.sheets;
            assert!(format(&s.format).is_some(), "{}: {}", w.id, s.format);
            assert!(title_block_text(&m, &s.title_block).is_some(), "{}", w.id);
            for id in s.series.iter().chain(s.margins.keys()) {
                assert!(file().series.contains_key(id), "{}: {id}", w.id);
            }
        }
    }
}
