//! External design codes (plugins): a code can live outside StructureCraft as any executable that
//! speaks JSON lines on stdin/stdout. A manifest `*.toml` in a folder listed in the
//! `STCAD_PLUGINS` environment variable declares it:
//!
//! ```toml
//! format = 1
//! id = "demo-asd:2024"          # stable, versioned identifier
//! aliases = ["demo-asd"]
//! family = "steel"              # steel | concrete
//! workspaces = ["us"]           # where the code may be used
//! command = ["python", "asd.py"] # relative paths resolve from the manifest's folder
//! ```
//!
//! The process starts on first use and stays alive. For each element StructureCraft writes one
//! line `{"method":"check_member","element":…,"props":…,"results":[…]}` (the same data built-in
//! codes receive) and reads one line `{"checks":[CheckResult…]}` or `{"error":"…"}`. Checks come
//! back with their calculation records and appear in tables, reports and `explain` like the
//! built-in ones; results that name another element are dropped.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command as Process, Stdio};
use std::sync::Mutex;

use core_bim::MaterialFamily;
use design_codes::{CheckContext, CheckResult, DesignCode};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub id: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub family: String,
    #[serde(default)]
    pub workspaces: Vec<String>,
    pub command: Vec<String>,
}

struct Running {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

/// A design code served by an external process.
pub struct ExternalCode {
    id: &'static str,
    aliases: &'static [&'static str],
    family: MaterialFamily,
    pub workspaces: Vec<String>,
    command: Vec<String>,
    dir: PathBuf,
    process: Mutex<Option<Running>>,
}

impl ExternalCode {
    pub fn from_manifest(m: Manifest, dir: &Path) -> Result<Self, String> {
        if m.format != 1 {
            return Err(format!("{}: unsupported plugin format {}", m.id, m.format));
        }
        if m.command.is_empty() || m.id.trim().is_empty() {
            return Err("a plugin needs an id and a command".into());
        }
        let family = match m.family.as_str() {
            "steel" => MaterialFamily::Steel,
            "concrete" => MaterialFamily::Concrete,
            f => {
                return Err(format!(
                    "{}: family must be steel or concrete, not '{f}'",
                    m.id
                ));
            }
        };
        // codes live for the whole program: leak the few strings the trait wants as 'static
        let id: &'static str = Box::leak(m.id.to_ascii_lowercase().into_boxed_str());
        let aliases: Vec<&'static str> = m
            .aliases
            .into_iter()
            .map(|a| &*Box::leak(a.to_ascii_lowercase().into_boxed_str()))
            .collect();
        Ok(ExternalCode {
            id,
            aliases: Box::leak(aliases.into_boxed_slice()),
            family,
            workspaces: m.workspaces,
            command: m.command,
            dir: dir.to_path_buf(),
            process: Mutex::new(None),
        })
    }

    fn start(&self) -> Result<Running, String> {
        let program = {
            let p = Path::new(&self.command[0]);
            if p.is_relative() && self.dir.join(p).exists() {
                self.dir.join(p)
            } else {
                p.to_path_buf()
            }
        };
        let args: Vec<PathBuf> = self.command[1..]
            .iter()
            .map(|a| {
                if self.dir.join(a).exists() {
                    self.dir.join(a)
                } else {
                    PathBuf::from(a)
                }
            })
            .collect();
        let spawn = |program: &Path| {
            Process::new(program)
                .args(&args)
                .current_dir(&self.dir)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
        };
        // "python" is "python3" on some systems and the other way round
        let mut child = spawn(&program)
            .or_else(|e| match program.to_str() {
                Some("python") => spawn(Path::new("python3")),
                Some("python3") => spawn(Path::new("python")),
                _ => Err(e),
            })
            .map_err(|e| format!("{}: cannot start {}: {e}", self.id, program.display()))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("no stdout")?);
        Ok(Running {
            child,
            stdin,
            stdout,
        })
    }

    fn request(&self, line: &str) -> Result<serde_json::Value, String> {
        let mut guard = self.process.lock().map_err(|_| "plugin lock poisoned")?;
        if guard.is_none() {
            *guard = Some(self.start()?);
        }
        let r = guard.as_mut().expect("started");
        let io = (|| -> std::io::Result<String> {
            writeln!(r.stdin, "{line}")?;
            r.stdin.flush()?;
            let mut reply = String::new();
            r.stdout.read_line(&mut reply)?;
            Ok(reply)
        })();
        match io {
            Ok(reply) if !reply.trim().is_empty() => {
                serde_json::from_str(&reply).map_err(|e| format!("{}: bad reply: {e}", self.id))
            }
            Ok(_) | Err(_) => {
                // the process died: start again on the next request
                if let Some(mut dead) = guard.take() {
                    let _ = dead.child.kill();
                }
                Err(format!("{}: the plugin process stopped", self.id))
            }
        }
    }
}

impl Drop for ExternalCode {
    fn drop(&mut self) {
        if let Ok(mut g) = self.process.lock()
            && let Some(mut r) = g.take()
        {
            let _ = r.child.kill();
        }
    }
}

impl DesignCode for ExternalCode {
    fn id(&self) -> &'static str {
        self.id
    }
    fn aliases(&self) -> &'static [&'static str] {
        self.aliases
    }
    fn family(&self) -> MaterialFamily {
        self.family
    }
    fn check_member(&self, ctx: &CheckContext) -> Vec<CheckResult> {
        let req = serde_json::json!({
            "method": "check_member",
            "element": ctx.element,
            "props": ctx.props,
            "results": ctx.results,
        });
        match self.request(&req.to_string()) {
            Ok(v) => {
                if let Some(e) = v.get("error").and_then(|e| e.as_str()) {
                    eprintln!("{}: {e}", self.id);
                    return vec![];
                }
                let checks: Vec<CheckResult> = v
                    .get("checks")
                    .cloned()
                    .and_then(|c| serde_json::from_value(c).ok())
                    .unwrap_or_default();
                checks
                    .into_iter()
                    .filter(|c| c.element == ctx.element.id)
                    .collect()
            }
            Err(e) => {
                eprintln!("{e}");
                vec![]
            }
        }
    }
}

/// Plugins declared in the folders of `STCAD_PLUGINS` (OS path list); broken manifests are
/// reported on stderr and skipped.
pub fn load() -> Vec<ExternalCode> {
    let Some(dirs) = std::env::var_os("STCAD_PLUGINS") else {
        return vec![];
    };
    let mut out = vec![];
    for dir in std::env::split_paths(&dirs) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "toml"))
            .collect();
        files.sort();
        for f in files {
            let parsed = std::fs::read_to_string(&f)
                .map_err(|e| e.to_string())
                .and_then(|t| toml::from_str::<Manifest>(&t).map_err(|e| e.to_string()))
                .and_then(|m| ExternalCode::from_manifest(m, &dir));
            match parsed {
                Ok(c) => out.push(c),
                Err(e) => eprintln!("plugin {}: {e}", f.display()),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, ExecContext, Session};
    use analysis_engine::PropertyResolver;
    use core_bim::Origin;

    /// The example plugin (Python) checks the example frame's steel beam. Skipped without Python.
    #[test]
    fn example_plugin_checks_a_beam() {
        let has_python = ["python", "python3"].iter().any(|p| {
            std::process::Command::new(p)
                .arg("--version")
                .output()
                .is_ok_and(|o| o.status.success())
        });
        if !has_python {
            eprintln!("python not found: plugin test skipped");
            return;
        }
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/demo-asd");
        let m: Manifest =
            toml::from_str(&std::fs::read_to_string(dir.join("demo-asd.toml")).unwrap()).unwrap();
        let code = ExternalCode::from_manifest(m, &dir).unwrap();
        assert_eq!(code.id(), "demo-asd:2024");
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let results = s.analyze().clone();
        let beam = s
            .model()
            .elements
            .values()
            .find(|e| e.label() == "SB1")
            .unwrap()
            .clone();
        let props = crate::resolver::DomainResolver.resolve(&beam).unwrap();
        let ctx = CheckContext {
            element: &beam,
            props: &props,
            results: results.for_element(beam.id).collect(),
        };
        let checks = code.check_member(&ctx);
        assert_eq!(checks.len(), 2, "{checks:?}");
        assert!(
            checks
                .iter()
                .all(|c| c.code == "demo-asd:2024" && !c.steps.is_empty())
        );
    }
}
