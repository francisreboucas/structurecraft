//! `stcad env`: the environments of RFC 0014 (list, show one, validate a folder).

use std::path::Path;
use std::process::ExitCode;

use app_api::ApiError;
use app_api::environment::files::{self, Environment, Origin};
use app_api::workspace::{self, Workspace};
use clap::Subcommand;

#[derive(Subcommand)]
pub enum EnvCmd {
    /// Lists the environments this build has: id, older ids, title, codes and combinations.
    List,
    /// One environment: its manifest values and its library files.
    Show { id: String },
    /// Admits an environment folder (or a built-in id) as the app would and lists every
    /// refusal with its file and code. Exit code 2 when it is refused.
    Validate { target: String },
}

fn origin(env: &Environment) -> String {
    match &env.origin {
        Origin::BuiltIn => "built in".into(),
        Origin::Folder(p) => p.display().to_string(),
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
                println!("{}", serde_json::Value::Array(v));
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
                files::find_builtin(target).cloned().ok_or_else(|| {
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
                Workspace::from_environment(env).map_err(|e| {
                    vec![files::Refusal {
                        code: "ENV_INVALID",
                        file: files::MANIFEST.into(),
                        message: e,
                    }]
                })
            });
            match result {
                Ok(w) => {
                    if json {
                        println!("{}", serde_json::json!({"ok": true, "id": w.id}));
                    } else {
                        println!("{}: ok", w.id);
                    }
                }
                Err(refusals) => {
                    if json {
                        let v: Vec<_> = refusals
                            .iter()
                            .map(|r| {
                                serde_json::json!({"code": r.code, "file": r.file, "message": r.message})
                            })
                            .collect();
                        println!("{}", serde_json::json!({"ok": false, "refusals": v}));
                    } else {
                        for r in &refusals {
                            eprintln!("{r}");
                        }
                    }
                    return Ok(ExitCode::from(2));
                }
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
