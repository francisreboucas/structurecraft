//! `stcad buckling`: linear buckling of a project's 3D frame, the elastic critical load factor
//! of every ultimate combination.

use std::path::PathBuf;
use std::process::ExitCode;

use app_api::{ApiError, Session, report};
use clap::Args;

#[derive(Args)]
pub struct BucklingArgs {
    pub file: PathBuf,
    /// Modes per combination (the lowest load factors), 1 to 50.
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u8).range(1..=50))]
    pub modes: u8,
    /// Put the buckling shapes in the JSON output.
    #[arg(long)]
    pub shapes: bool,
}

pub fn run(s: &Session, a: &BucklingArgs, json: bool) -> Result<ExitCode, ApiError> {
    let mut r = s.buckling(a.modes.into());
    if json {
        if !a.shapes {
            r.clear_shapes();
        }
        println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
    } else {
        print!("{}", report::buckling_table(&r));
    }
    Ok(if r.solved {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}
