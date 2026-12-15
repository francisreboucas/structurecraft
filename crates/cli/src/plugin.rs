//! `stcad plugin`: the packages of RFC 0009 (list, install, switch on and off, check).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use app_api::ApiError;
use app_api::plugins;
use clap::Subcommand;

#[derive(Subcommand)]
pub enum PluginCmd {
    /// Lists the packages found (plugins folder and STCAD_PLUGINS): status and what each provides.
    List,
    /// Everything about one package: manifest, folder, contributions and their parameters.
    Info { id: String },
    /// Copies a package folder (with its plugin.toml) into the plugins folder, enabled.
    /// A plugin runs with your permissions: install only packages you trust.
    Install {
        folder: PathBuf,
        /// Replace an installed package with the same id (to update it).
        #[arg(long)]
        replace: bool,
    },
    /// Deletes an installed package.
    Remove { id: String },
    /// Switches a package on (from the next start).
    Enable { id: String },
    /// Switches a package off (from the next start) without removing it.
    Disable { id: String },
    /// Checks a package folder without installing it: manifest, catalogs, and whether its process
    /// starts and answers.
    Check { folder: PathBuf },
    /// Prints the plugins folder.
    Dir,
    /// Runs a plugin generator on a project as one transaction (one undo), e.g.
    /// `stcad plugin run project.stcad demo-truss:portal --param span=15 --param bays=4`.
    Run {
        file: PathBuf,
        /// `<package>:<generator>`
        generator: String,
        /// A parameter as key=value (lengths in m); repeat for each. Missing ones take their
        /// defaults (`stcad plugin info <package>` lists them).
        #[arg(long = "param", value_name = "KEY=VALUE")]
        params: Vec<String>,
        /// Elements the generator works on (marks or ids, comma separated).
        #[arg(long, value_delimiter = ',')]
        select: Vec<String>,
        /// Shows what it would change without changing the project.
        #[arg(long)]
        dry_run: bool,
    },
}

/// The `generate` command of `stcad plugin run`, with the parameters typed on the command line
/// read by the types the manifest declares.
pub fn generate_command(
    generator: &str,
    params: &[String],
    select: &[String],
) -> Result<app_api::Command, ApiError> {
    let (package, id) = generator
        .split_once(':')
        .ok_or_else(|| err(format!("'{generator}': write <package>:<generator>")))?;
    let r = plugins::registry();
    let (_, m) = r.active_package(package).ok_or_else(|| {
        err(format!(
            "plugin '{package}' is not installed or not enabled"
        ))
    })?;
    let decl = m.generator(id).ok_or_else(|| {
        let known: Vec<&str> = m.generators.iter().map(|g| g.id.as_str()).collect();
        err(format!(
            "plugin '{package}' has no generator '{id}' (it has: {})",
            known.join(", ")
        ))
    })?;
    let mut map = serde_json::Map::new();
    for kv in params {
        let (k, v) = kv
            .split_once('=')
            .ok_or_else(|| err(format!("--param {kv}: write key=value")))?;
        let p = decl
            .params
            .iter()
            .find(|p| p.key == k.trim())
            .ok_or_else(|| err(format!("{generator} has no parameter '{k}'")))?;
        map.insert(p.key.clone(), p.parse_text(v).map_err(err)?);
    }
    Ok(app_api::Command::Generate {
        plugin: package.to_string(),
        generator: id.to_string(),
        params: map,
        selection: select.to_vec(),
    })
}

fn home() -> Result<PathBuf, ApiError> {
    plugins::home()
        .ok_or_else(|| ApiError::Other("no configuration folder found: set STCAD_HOME".into()))
}

fn err(e: String) -> ApiError {
    ApiError::Other(e)
}

const RESTART: &str = "(applies the next time StructureCraft starts)";

pub fn run(cmd: &PluginCmd, locale: &str, json: bool) -> Result<ExitCode, ApiError> {
    let r = plugins::registry();
    match cmd {
        PluginCmd::List => {
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&r.to_json(locale)).unwrap_or_default()
                );
                return Ok(ExitCode::SUCCESS);
            }
            if let Some(h) = &r.home {
                println!("plugins folder: {}", plugins::plugins_dir(h).display());
            }
            if r.packages.is_empty() {
                println!("no plugins installed (stcad plugin install <folder>)");
            }
            for p in &r.packages {
                print_line(p, locale);
            }
        }
        PluginCmd::Info { id } => {
            let p = r
                .package(id)
                .ok_or_else(|| err(format!("no plugin '{id}' (stcad plugin list)")))?;
            let v = p.to_json(locale);
            if json {
                println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            } else {
                print_info(&v);
            }
        }
        PluginCmd::Install { folder, replace } => {
            let h = home()?;
            let m = plugins::install(&h, folder, *replace).map_err(err)?;
            println!(
                "installed {} {} in {} {RESTART}",
                m.id,
                m.version,
                plugins::plugins_dir(&h).join(&m.id).display()
            );
            println!("note: a plugin runs with your permissions; install only packages you trust");
        }
        PluginCmd::Remove { id } => {
            let h = home()?;
            if r.package(id)
                .is_some_and(|p| p.source == plugins::Source::Env)
            {
                return Err(err(format!(
                    "'{id}' comes from STCAD_PLUGINS, not the plugins folder: disable it instead"
                )));
            }
            plugins::remove(&h, id).map_err(err)?;
            println!("removed {id} {RESTART}");
        }
        PluginCmd::Enable { id } | PluginCmd::Disable { id } => {
            let on = matches!(cmd, PluginCmd::Enable { .. });
            if r.package(id).is_none() {
                return Err(err(format!("no plugin '{id}' (stcad plugin list)")));
            }
            plugins::set_enabled(&home()?, id, on).map_err(err)?;
            println!("{} {id} {RESTART}", if on { "enabled" } else { "disabled" });
        }
        PluginCmd::Check { folder } => return check(folder, json),
        PluginCmd::Run { .. } => unreachable!("run by main, which opens projects"),
        PluginCmd::Dir => {
            let h = home()?;
            println!("{}", plugins::plugins_dir(&h).display());
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn print_line(p: &plugins::Package, locale: &str) {
    let status = match (&p.error, p.enabled) {
        (Some(_), _) => "broken",
        (None, true) => "enabled",
        (None, false) => "disabled",
    };
    let version = p
        .manifest
        .as_ref()
        .map(|m| m.version.clone())
        .unwrap_or_default();
    let provides = p
        .manifest
        .as_ref()
        .map(|m| {
            m.provides()
                .iter()
                .map(|(k, n)| format!("{n} {k}{}", if *n == 1 { "" } else { "s" }))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    println!(
        "{:<20} {:<9} {:<8} {}  [{}]",
        p.id,
        version,
        status,
        p.name(locale),
        provides
    );
    if let Some(e) = &p.error {
        println!("{:<20} {e}", "");
    }
}

fn print_info(v: &serde_json::Value) {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    println!("{} {} — {}", s("id"), s("version"), s("name"));
    if !s("description").is_empty() {
        println!("  {}", s("description"));
    }
    println!("  status:  {}", s("status"));
    if let Some(api) = v["api_version"].as_u64() {
        println!("  plugin API: {api}");
    }
    if !s("error").is_empty() {
        println!("  error:   {}", s("error"));
    }
    println!("  folder:  {}", s("folder"));
    if let Some(a) = v["authors"].as_array().filter(|a| !a.is_empty()) {
        let names: Vec<&str> = a.iter().filter_map(|x| x.as_str()).collect();
        println!("  authors: {}", names.join(", "));
    }
    if !s("license").is_empty() {
        println!("  license: {}", s("license"));
    }
    for c in v["codes"].as_array().into_iter().flatten() {
        println!(
            "  code      {} ({}; used where an environment names it)",
            c["id"].as_str().unwrap_or(""),
            c["family"].as_str().unwrap_or(""),
        );
    }
    for c in v["catalogs"].as_array().into_iter().flatten() {
        println!("  catalog   {}", c.as_str().unwrap_or(""));
    }
    for e in v["environments"].as_array().into_iter().flatten() {
        println!("  environment {}", e.as_str().unwrap_or(""));
    }
    for x in v["extends"].as_array().into_iter().flatten() {
        println!(
            "  extends   {}: {}",
            x["environment"].as_str().unwrap_or(""),
            x["libraries"]
        );
    }
    for (kind, key) in [
        ("component", "components"),
        ("generator", "generators"),
        ("exporter", "exporters"),
    ] {
        for c in v[key].as_array().into_iter().flatten() {
            println!(
                "  {kind:<9} {} — {}",
                c["id"].as_str().unwrap_or(""),
                c["name"].as_str().unwrap_or("")
            );
            for p in c["params"].as_array().into_iter().flatten() {
                println!(
                    "              {} ({}{}) {}",
                    p["key"].as_str().unwrap_or(""),
                    p["type"].as_str().unwrap_or(""),
                    if p["default"].is_null() {
                        String::new()
                    } else {
                        format!(", default {}", p["default"])
                    },
                    p["label"].as_str().unwrap_or("")
                );
            }
        }
    }
}

fn check(folder: &Path, json: bool) -> Result<ExitCode, ApiError> {
    let rep = plugins::check(folder).map_err(err)?;
    let mut ok = true;
    let catalogs: Vec<serde_json::Value> = rep
        .catalogs
        .iter()
        .map(|(f, r)| {
            ok &= r.is_ok();
            serde_json::json!({"file": f.display().to_string(), "error": r.as_ref().err()})
        })
        .collect();
    let process = rep.process.as_ref().map(|r| {
        ok &= r.is_ok();
        r.as_ref().err().cloned()
    });
    if json {
        let v = serde_json::json!({
            "id": rep.manifest.id, "ok": ok, "catalogs": catalogs,
            "api_version": rep.manifest.api_version, "warnings": rep.manifest.warnings(),
            "process": process.map(|e| serde_json::json!({"started": e.is_none(), "error": e})),
        });
        println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
    } else {
        println!("manifest  ok: {} {}", rep.manifest.id, rep.manifest.version);
        for w in rep.manifest.warnings() {
            println!("manifest  warning: {w}");
        }
        for (f, r) in &rep.catalogs {
            match r {
                Ok(()) => println!("catalog   ok: {}", f.display()),
                Err(e) => println!("catalog   FAILED: {}: {e}", f.display()),
            }
        }
        match &process {
            Some(None) => println!("process   ok: started and answered"),
            Some(Some(e)) => println!("process   FAILED: {e}"),
            None => {}
        }
    }
    Ok(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}
