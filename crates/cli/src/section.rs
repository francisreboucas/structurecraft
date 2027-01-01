//! `stcad section`: the properties of a section from its outline, with the torsion constant, the
//! shear centre and the warping constant by finite elements (RFC 0023).

use std::process::ExitCode;

use app_api::{ApiError, section_props};
use clap::Args;

#[derive(Args)]
pub struct SectionArgs {
    /// A section of the catalogs or by its dimensions ("W250x25.3", "PS 500x250x8x16", "20x50"
    /// in cm), to compare its outline's properties with the ones in use.
    #[arg(required_unless_present = "outline", conflicts_with = "outline")]
    pub section: Option<String>,
    /// The points of the outline in mm, "x,y x,y x,y …".
    #[arg(long, value_name = "POINTS", allow_hyphen_values = true)]
    pub outline: Option<String>,
    /// The points of a hole in mm (repeat for more).
    #[arg(
        long = "hole",
        value_name = "POINTS",
        requires = "outline",
        allow_hyphen_values = true
    )]
    pub holes: Vec<String>,
}

fn points(s: &str) -> Result<Vec<[f64; 2]>, ApiError> {
    s.split_whitespace()
        .map(|p| {
            p.split_once(',')
                .and_then(|(x, y)| {
                    Some([x.parse::<f64>().ok()? * 1e-3, y.parse::<f64>().ok()? * 1e-3])
                })
                .ok_or_else(|| ApiError::Other(format!("invalid point '{p}', expected x,y in mm")))
        })
        .collect()
}

pub fn run(a: &SectionArgs, json: bool) -> Result<ExitCode, ApiError> {
    let r = match (&a.section, &a.outline) {
        (Some(s), _) => section_props::of_section(&crate::parse_section(None, s)?)?,
        (None, Some(o)) => {
            let holes = a
                .holes
                .iter()
                .map(|h| points(h))
                .collect::<Result<Vec<_>, _>>()?;
            section_props::of_outline(&points(o)?, &holes)?
        }
        (None, None) => return Err(ApiError::Other("give a section or its outline".into())),
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
    } else {
        print!("{}", section_props::text(&r));
    }
    Ok(ExitCode::SUCCESS)
}
