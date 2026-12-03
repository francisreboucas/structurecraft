//! `stcad script`: Python scripts on a project, with the embedded interpreter (RFC 0009).

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use app_api::{ApiError, Session};
use clap::Subcommand;

#[derive(Subcommand)]
pub enum ScriptCmd {
    /// Runs a Python script on a project: `import structurecraft as sc`. Each change is a
    /// transaction saved as it is made; a script that fails stops there with its traceback
    /// (exit status 1), keeping what it committed (use `with sc.batch():` for all-or-nothing).
    Run {
        file: PathBuf,
        script: PathBuf,
        /// Runs it on a copy in memory: the project is not changed.
        #[arg(long)]
        dry_run: bool,
        /// The script's arguments (`sys.argv[1:]`, `sc.args`), after `--`.
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Runs one line of Python with `sc` imported (a lone expression prints its value), e.g.
    /// `stcad script eval project.stcad "len(sc.elements('beam'))"`.
    Eval {
        file: PathBuf,
        code: String,
        /// Runs it on a copy in memory: the project is not changed.
        #[arg(long)]
        dry_run: bool,
    },
}

fn open(file: &std::path::Path, dry_run: bool) -> Result<Session, ApiError> {
    let mut s = Session::open(file)?;
    if dry_run {
        s.detach();
    }
    Ok(s)
}

pub fn run(cmd: &ScriptCmd) -> Result<ExitCode, ApiError> {
    let mut print = |t: &str| {
        let mut o = std::io::stdout().lock();
        let _ = o.write_all(t.as_bytes());
        let _ = o.flush();
    };
    let r = match cmd {
        ScriptCmd::Run {
            file,
            script,
            dry_run,
            args,
        } => {
            let source = std::fs::read_to_string(script)
                .map_err(|e| ApiError::Other(format!("{}: {e}", script.display())))?;
            let mut s = open(file, *dry_run)?;
            app_api::scripting::run(
                &mut s,
                &source,
                &script.display().to_string(),
                args.clone(),
                &mut print,
            )
        }
        ScriptCmd::Eval {
            file,
            code,
            dry_run,
        } => {
            let mut s = open(file, *dry_run)?;
            app_api::scripting::eval(&mut s, code, &mut print)
        }
    };
    match r.error {
        Some(tb) => {
            eprint!("{tb}");
            if r.commits > 0 {
                eprintln!(
                    "{} transaction(s) committed before the error stay in the project",
                    r.commits
                );
            }
            Ok(ExitCode::from(1))
        }
        None => Ok(ExitCode::SUCCESS),
    }
}
