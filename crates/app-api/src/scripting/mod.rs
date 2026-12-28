//! Python scripts over a [`Session`] (RFC 0009): the host that answers the `structurecraft`
//! module's calls, and the helpers the CLI and the app run scripts with.

use std::path::Path;

use core_bim::Origin;
use serde_json::{Value, json};

use crate::{Command, ExecContext, Session};

/// The `structurecraft` module, as Python source.
pub const MODULE: &str = include_str!("structurecraft.py");

/// The modules a script can import beyond the standard library.
pub fn modules() -> Vec<(String, String)> {
    vec![("structurecraft".into(), MODULE.into())]
}

/// What a script asks of the session.
pub struct ScriptHost<'a> {
    session: &'a mut Session,
    /// Intent of transactions that do not name one: `script <file>`.
    intent: String,
    output: &'a mut dyn FnMut(&str),
    /// Transactions committed.
    pub commits: usize,
}

impl<'a> ScriptHost<'a> {
    pub fn new(session: &'a mut Session, intent: String, output: &'a mut dyn FnMut(&str)) -> Self {
        ScriptHost {
            session,
            intent,
            output,
            commits: 0,
        }
    }

    fn ctx(&self, intent: Option<&str>) -> ExecContext {
        ExecContext::local_human(Origin::Script, intent.unwrap_or(&self.intent))
    }

    fn answer(&mut self, method: &str, a: &Value) -> Result<Value, String> {
        let s = &mut *self.session;
        let text = |k: &str| a.get(k).and_then(Value::as_str);
        let v = |x: Result<Value, serde_json::Error>| x.map_err(|e| e.to_string());
        match method {
            "model" => v(serde_json::to_value(s.model())),
            "elements" => {
                let kind = text("kind");
                let list: Vec<_> = s
                    .elements()
                    .into_iter()
                    .filter(|e| kind.is_none_or(|k| e.category == k))
                    .collect();
                v(serde_json::to_value(list))
            }
            "element" => {
                let r = text("ref").ok_or("element(ref): give a name or an id")?;
                let id = s.model().resolve(r).map_err(|e| e.to_string())?;
                v(serde_json::to_value(&s.model().elements[&id]))
            }
            "execute" => {
                let cmds: Vec<Command> =
                    serde_json::from_value(a.get("commands").cloned().unwrap_or_default())
                        .map_err(|e| format!("a command is not valid: {e}"))?;
                if cmds.is_empty() {
                    return Ok(Value::Null);
                }
                let ctx = self.ctx(text("intent"));
                let r = self
                    .session
                    .execute(&cmds, &ctx)
                    .map_err(|e| e.to_string())?;
                self.commits += 1;
                v(serde_json::to_value(r))
            }
            "undo" | "redo" => {
                let ctx = self.ctx(None);
                let r = if method == "undo" {
                    self.session.undo(&ctx)
                } else {
                    self.session.redo(&ctx)
                };
                self.commits += 1;
                r.map(Value::from).map_err(|e| e.to_string())
            }
            "analyze" => v(serde_json::to_value(s.analyze())),
            "check" => match text("code") {
                Some(c) => v(serde_json::to_value(s.check(c).map_err(|e| e.to_string())?)),
                None => v(serde_json::to_value(s.check_all())),
            },
            "validate" => v(serde_json::to_value(s.validate())),
            "summary" => v(serde_json::to_value(s.summary())),
            "workspace" => {
                let w = s.workspace();
                Ok(json!({
                    "id": w.id,
                    "legacy_id": w.legacy_id,
                    "units": w.units,
                    "codes": s.active_codes(),
                    "steel_grades": w.steel_grades,
                    "concrete_classes": w.concrete_classes,
                    "locale": w.locale,
                }))
            }
            "section" => {
                let d = text("designation").ok_or("section(designation): give a designation")?;
                let p = environment::section::of_catalog(d)
                    .ok_or_else(|| format!("no catalog section '{d}'"))?;
                let mut out = serde_json::to_value(p).map_err(|e| e.to_string())?;
                if let Some((source, status)) = steel_domain::catalog::provenance(d) {
                    out["source"] = source.into();
                    out["status"] = status.into();
                }
                Ok(out)
            }
            "plugins" => {
                let locale = s.model().info.locale.clone();
                Ok(crate::plugins::registry().to_json(&locale))
            }
            other => Err(format!("unknown call {other}")),
        }
    }
}

impl python::Host for ScriptHost<'_> {
    fn call(&mut self, method: &str, args: &str) -> Result<String, String> {
        let a: Value = serde_json::from_str(args).map_err(|e| e.to_string())?;
        self.answer(method, &a).map(|v| v.to_string())
    }

    fn output(&mut self, text: &str) {
        (self.output)(text);
    }
}

/// How a script run went.
#[derive(Debug, Clone)]
pub struct Run {
    pub output: String,
    /// The traceback of the exception that stopped it.
    pub error: Option<String>,
    /// Transactions committed (they stay when the script fails later).
    pub commits: usize,
}

/// Runs `source` (named `filename`) on the session with `args` as `sys.argv[1:]`, passing what
/// it prints to `output` as it comes.
pub fn run(
    s: &mut Session,
    source: &str,
    filename: &str,
    args: Vec<String>,
    output: &mut dyn FnMut(&str),
) -> Run {
    let name = Path::new(filename)
        .file_name()
        .map_or(filename.to_string(), |n| n.to_string_lossy().into_owned());
    let dir = Path::new(filename).parent().map(Path::to_path_buf);
    let mut host = ScriptHost::new(s, format!("script {name}"), output);
    let o = python::run(
        python::Script {
            source: source.into(),
            filename: filename.into(),
            args,
            modules: modules(),
            path: dir
                .filter(|d| !d.as_os_str().is_empty())
                .into_iter()
                .collect(),
        },
        &mut host,
    );
    Run {
        output: o.output,
        error: o.error,
        commits: host.commits,
    }
}

/// Runs a one-liner (a lone expression shows its value) with `structurecraft` imported as `sc`.
pub fn eval(s: &mut Session, code: &str, output: &mut dyn FnMut(&str)) -> Run {
    let mut host = ScriptHost::new(s, "script eval".into(), output);
    let o = python::eval(code, "import structurecraft as sc", modules(), &mut host);
    Run {
        output: o.output,
        error: o.error,
        commits: host.commits,
    }
}

#[cfg(test)]
mod tests;
