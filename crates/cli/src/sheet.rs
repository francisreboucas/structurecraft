//! `stcad sheet`: the drawing sheets of RFC 0017 (list them, write them as PDF or DXF).

use std::path::PathBuf;

use app_api::ApiError;
use app_api::deliverables::sheets::{Context, formatter, list};
use app_api::sheets::{SheetFile, export, today};
use clap::{Subcommand, ValueEnum};

use crate::{Cli, open};

#[derive(Subcommand)]
pub enum SheetCmd {
    /// Lists the sheets with what is on them and what is wrong with them.
    List { file: PathBuf },
    /// Writes the sheets: OUT is a .pdf with every sheet, or a folder with a file for each.
    Export {
        file: PathBuf,
        out: PathBuf,
        /// Only these, by number or id.
        #[arg(long, value_delimiter = ',')]
        sheets: Vec<String>,
        /// The layers' colours instead of black (PDF).
        #[arg(long)]
        color: bool,
        /// Of the files in a folder.
        #[arg(long)]
        format: Option<Format>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    Pdf,
    Dxf,
}

pub fn run(cli: &Cli, cmd: &SheetCmd) -> Result<(), ApiError> {
    match cmd {
        SheetCmd::List { file } => {
            let (s, out) = open(cli, file)?;
            let today = today();
            let cx = Context {
                fmt: &out.fmt,
                today: &today,
                images: true,
            };
            let sheets = list(s.model(), &cx);
            out.print(&sheets, || {
                if sheets.is_empty() {
                    return out.fmt.tr("sheet.none", &[]) + "\n";
                }
                let mut t = String::new();
                for s in &sheets {
                    let rev = s.revision.as_deref().unwrap_or("-");
                    t += &format!("{}  {}  {}  {rev}\n", s.number, s.title, s.format);
                    for i in &s.items {
                        let scale = i.scale.map_or(String::new(), |n| format!("  1:{n}"));
                        let id = &i.id.to_string()[..8];
                        t += &format!("  {id}  {}{scale}\n", i.shows);
                    }
                    for w in &s.warnings {
                        t += &format!("  ! {w}\n");
                    }
                }
                t
            });
        }
        SheetCmd::Export {
            file,
            out: dest,
            sheets,
            color,
            format,
        } => {
            let (s, out) = open(cli, file)?;
            let m = s.model();
            let ids = sheets
                .iter()
                .map(|r| {
                    m.resolve_sheet(r)
                        .map_err(|e| ApiError::Other(e.to_string()))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let one = dest
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
            let kind = match (one, format) {
                (true, None | Some(Format::Pdf)) => SheetFile::Pdf,
                (true, Some(Format::Dxf)) => {
                    return Err(ApiError::Other("--format dxf writes to a folder".into()));
                }
                (false, Some(Format::Dxf)) => SheetFile::DxfEach,
                (false, Some(Format::Pdf)) => SheetFile::PdfEach,
                (false, None) => {
                    return Err(ApiError::Other(
                        "OUT is a .pdf, or a folder with --format pdf|dxf".into(),
                    ));
                }
            };
            // the sheets speak the project's language unless --lang says otherwise
            let fmt = match &cli.lang {
                Some(_) => out.fmt,
                None => formatter(m, out.fmt.units),
            };
            let done = export(m, &ids, kind, *color, &fmt, dest).map_err(ApiError::Other)?;
            for w in &done.warnings {
                eprintln!("{w}");
            }
            for f in &done.files {
                println!("{}", f.display());
            }
        }
    }
    Ok(())
}
