//! `stcad env`: the environments of RFC 0014 (list, show one, validate a folder).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use app_api::core_bim::Origin as TxOrigin;
use app_api::environment::files::{self, Environment, Origin};
use app_api::workspace::{self, Workspace};
use app_api::{ApiError, ExecContext, Session};
use clap::Subcommand;

#[derive(Subcommand)]
pub enum EnvCmd {
    /// Lists the environments this build has: id, older ids, title, codes and combinations.
    List,
    /// One environment: its manifest values and its library files.
    Show { id: String },
    /// Admits an environment folder (or an id) as the app would and lists every refusal with its
    /// file and code. Exit code 2 when it is refused.
    Validate { target: String },
    /// What differs from environment A to B: files, sections, materials and bars offered,
    /// codes, combinations and parameters (the same diff `project env update` shows).
    Diff { a: String, b: String },
    /// Makes a new environment, blank or based on another (a copy that is independent from then
    /// on), in your environments folder or `--dir`. `--libraries` adds the tables of a folder
    /// (official manufacturer tables, an office's materials): each goes to the slot its kind
    /// names.
    New {
        id: String,
        /// Start from the blank environment (no standard).
        #[arg(long, conflicts_with = "from")]
        blank: bool,
        /// The environment to copy.
        #[arg(long, value_name = "ID", required_unless_present = "blank")]
        from: Option<String>,
        /// Where to make it (default: the user's environments folder).
        #[arg(long, value_name = "PATH")]
        dir: Option<PathBuf>,
        /// A folder whose `*.toml` libraries are added.
        #[arg(long, value_name = "FOLDER")]
        libraries: Option<PathBuf>,
    },
    /// Prints the user's environments folder.
    Dir,
}

#[derive(Subcommand)]
pub enum ProjectCmd {
    /// The project's environment.
    #[command(subcommand)]
    Env(ProjectEnvCmd),
}

#[derive(Subcommand)]
pub enum ProjectEnvCmd {
    /// Updates the environment a project carries to the installed version of it, or moves the
    /// project to another environment with `--to` (one undoable transaction). Shows what
    /// changes; refused, with the list, when the project uses a section, material or bar the
    /// new environment lacks.
    Update {
        file: PathBuf,
        #[arg(long, value_name = "ID")]
        to: Option<String>,
        /// Only show what would change.
        #[arg(long)]
        dry_run: bool,
    },
}

pub fn run_project(cmd: &ProjectCmd, json: bool) -> Result<ExitCode, ApiError> {
    let ProjectCmd::Env(ProjectEnvCmd::Update { file, to, dry_run }) = cmd;
    let ctx = ExecContext::local_human(TxOrigin::Cli, "change environment");
    let c = Session::change_environment(file, to.as_deref(), *dry_run, &ctx)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&c).unwrap_or_default());
        return Ok(ExitCode::SUCCESS);
    }
    print_diff(&c.diff);
    if c.applied {
        println!("{}: {} → {}", file.display(), c.from, c.to);
    } else if *dry_run {
        println!(
            "{}: would go {} → {} (dry run)",
            file.display(),
            c.from,
            c.to
        );
    } else {
        println!("{} already carries the installed {}", file.display(), c.to);
    }
    Ok(ExitCode::SUCCESS)
}

/// Prints a difference between two environments, one line per item.
pub(crate) fn print_diff(d: &workspace::Diff) {
    let list = |label: &str, v: &[String]| {
        for x in v {
            println!("  {label} {x}");
        }
    };
    list("+ file", &d.files_added);
    list("- file", &d.files_removed);
    list("~ file", &d.files_changed);
    list("+", &d.added);
    list("-", &d.removed);
    list("+ code", &d.codes_added);
    list("- code", &d.codes_removed);
    if let Some((a, b)) = &d.combinations {
        println!("  ~ combinations {a} → {b}");
    }
    if d.parameters_changed {
        println!("  ~ code parameters");
    }
}

/// The `*.toml` files of a folder, by name, sorted.
fn read_libraries(dir: &Path) -> Result<Vec<(String, String)>, ApiError> {
    let entries =
        std::fs::read_dir(dir).map_err(|e| ApiError::Other(format!("{}: {e}", dir.display())))?;
    let mut out = vec![];
    for e in entries.flatten() {
        let p = e.path();
        if p.is_file() && p.extension().is_some_and(|x| x == "toml") {
            let text = std::fs::read_to_string(&p)
                .map_err(|e| ApiError::Other(format!("{}: {e}", p.display())))?;
            out.push((e.file_name().to_string_lossy().to_string(), text));
        }
    }
    out.sort();
    Ok(out)
}

/// A workspace's refusal as an admission refusal: its code when the message starts with one.
fn refusal_of(e: String) -> files::Refusal {
    let (code, message) = match e.split_once(": ") {
        Some(("ENV_CONFLICT", rest)) => ("ENV_CONFLICT", rest.to_string()),
        Some(("ENV_PARAMETER", rest)) => ("ENV_PARAMETER", rest.to_string()),
        _ => ("ENV_INVALID", e),
    };
    files::Refusal {
        code,
        file: String::new(),
        message,
    }
}

fn print_refusals(refusals: &[files::Refusal], json: bool) {
    if json {
        let v: Vec<_> = refusals
            .iter()
            .map(|r| serde_json::json!({"code": r.code, "file": r.file, "message": r.message}))
            .collect();
        println!("{}", serde_json::json!({"ok": false, "refusals": v}));
    } else {
        for r in refusals {
            eprintln!("{r}");
        }
    }
}

fn origin(env: &Environment) -> String {
    match &env.origin {
        Origin::BuiltIn => "built in".into(),
        Origin::Folder(p) => p.display().to_string(),
        Origin::Plugin(pkg, _) => format!("plugin {pkg}"),
        Origin::Snapshot => "carried by a project".into(),
    }
}

fn summary(w: &Workspace, locale: &str) -> serde_json::Value {
    let env = w.environment;
    serde_json::json!({
        "id": w.id,
        "aliases": env.spec.aliases,
        "version": env.spec.version,
        "title": w.title_in(locale),
        "description": w.description_in(locale),
        "origin": origin(env),
        "status": env.spec.status,
        "units": w.units,
        "locale": w.locale,
        "codes": w.codes,
        "planned": w.planned,
        "combinations": {"engine": w.combinations_engine, "name": w.combinations_name},
        "parameters": w.parameters,
        "libraries": env.spec.libraries.listed().iter().map(|(f, k)| {
            serde_json::json!({"file": f, "kind": k})
        }).collect::<Vec<_>>(),
    })
}

pub fn run(cmd: &EnvCmd, locale: &str, json: bool) -> Result<ExitCode, ApiError> {
    match cmd {
        EnvCmd::List => {
            let all = workspace::all();
            if json {
                let v: Vec<_> = all.iter().map(|w| summary(w, locale)).collect();
                let refused: Vec<_> = files::refused()
                    .iter()
                    .map(|(dir, r)| {
                        serde_json::json!({"folder": dir, "refusals": r.iter().map(|r| r.to_string()).collect::<Vec<_>>()})
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::json!({"environments": v, "refused": refused})
                );
            } else {
                for w in all {
                    let aliases = &w.environment.spec.aliases;
                    let aka = if aliases.is_empty() {
                        String::new()
                    } else {
                        format!(" (also {})", aliases.join(", "))
                    };
                    println!(
                        "{}{aka}  {}\n    codes: {} · combinations: {} · units: {:?}",
                        w.id,
                        w.title_in(locale),
                        if w.codes.is_empty() {
                            "—".to_string()
                        } else {
                            w.codes.join(", ")
                        },
                        w.combinations_name,
                        w.units
                    );
                }
                for (dir, refusals) in files::refused() {
                    eprintln!("not offered: {dir}");
                    for r in refusals {
                        eprintln!("    {r}");
                    }
                }
            }
        }
        EnvCmd::Show { id } => {
            let w = workspace::find(id)
                .ok_or_else(|| ApiError::Other(format!("ENV_UNKNOWN: no environment '{id}'")))?;
            let v = summary(w, locale);
            if json {
                println!("{v}");
            } else {
                println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            }
        }
        EnvCmd::Validate { target } => {
            let admitted = if Path::new(target).is_dir() {
                files::read_folder(Path::new(target))
            } else {
                files::find(target).cloned().ok_or_else(|| {
                    vec![files::Refusal {
                        code: "ENV_UNKNOWN",
                        file: String::new(),
                        message: format!("'{target}' is neither a folder nor a built-in id"),
                    }]
                })
            };
            // admitted, then served: every name it gives must be one this build knows
            let result = admitted.and_then(|env| {
                let env: &'static Environment = Box::leak(Box::new(env));
                let w = Workspace::from_environment(env).map_err(|e| vec![refusal_of(e)])?;
                // the values it gives the codes' parameters must be ones the codes declare
                let bad = app_api::session::parameter_refusals(&w);
                if bad.is_empty() {
                    Ok(w)
                } else {
                    Err(bad.into_iter().map(refusal_of).collect())
                }
            });
            match result {
                Ok(w) => {
                    // a module no plugin provides is a warning here, and refused when checking
                    let missing = app_api::session::missing_modules(&w);
                    if json {
                        println!(
                            "{}",
                            serde_json::json!({"ok": true, "id": w.id, "warnings": missing})
                        );
                    } else {
                        for m in &missing {
                            eprintln!("warning: {m}");
                        }
                        println!("{}: ok", w.id);
                    }
                }
                Err(refusals) => {
                    print_refusals(&refusals, json);
                    return Ok(ExitCode::from(2));
                }
            }
        }
        EnvCmd::Diff { a, b } => {
            let get = |id: &str| {
                workspace::find(id).ok_or_else(|| ApiError::Other(format!("ENV_UNKNOWN: '{id}'")))
            };
            let d = workspace::diff(get(a)?, get(b)?);
            if json {
                println!("{}", serde_json::to_string_pretty(&d).unwrap_or_default());
            } else if d.is_empty() {
                println!("{a} and {b} are the same");
            } else {
                println!("{a} → {b}");
                print_diff(&d);
            }
        }
        EnvCmd::Dir => {
            let dir = files::user_dir().ok_or_else(|| {
                ApiError::Other("no configuration folder found: set STCAD_HOME".into())
            })?;
            println!("{}", dir.display());
        }
        EnvCmd::New {
            id,
            blank,
            from,
            dir,
            libraries,
        } => {
            let source = if *blank {
                "blank"
            } else {
                from.as_deref().unwrap_or("blank")
            };
            let base = files::find(source).ok_or_else(|| {
                ApiError::Other(format!("ENV_UNKNOWN: no environment '{source}'"))
            })?;
            let parent = match dir {
                Some(d) => d.clone(),
                None => files::user_dir().ok_or_else(|| {
                    ApiError::Other("no configuration folder found: set STCAD_HOME or --dir".into())
                })?,
            };
            std::fs::create_dir_all(&parent)
                .map_err(|e| ApiError::Other(format!("{}: {e}", parent.display())))?;
            let libs = match libraries {
                Some(l) => read_libraries(l)?,
                None => vec![],
            };
            let made = files::create(&parent, id, base, &libs);
            // admitted as a folder; now served: its names must agree with every environment's
            let served = made.and_then(|path| {
                let env = files::read_folder(&path)?;
                let env: &'static Environment = Box::leak(Box::new(env));
                match Workspace::from_environment(env) {
                    Ok(_) => Ok(path),
                    Err(e) => {
                        let _ = std::fs::remove_dir_all(&path);
                        Err(vec![refusal_of(e)])
                    }
                }
            });
            match served {
                Ok(path) => {
                    if json {
                        println!(
                            "{}",
                            serde_json::json!({"ok": true, "id": id, "folder": path, "based_on": source})
                        );
                    } else {
                        println!("{id}: made from {source} in {}", path.display());
                    }
                }
                Err(refusals) => {
                    print_refusals(&refusals, json);
                    return Ok(ExitCode::from(2));
                }
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
