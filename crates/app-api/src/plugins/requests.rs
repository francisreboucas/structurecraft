//! The requests StructureCraft sends to plugin packages for components, generators and
//! exporters (RFC 0009): `expand_component`, `generate` and `export`, with their checks.

use core_bim::Model;
use serde_json::{Map, Value, json};

use super::{Package, PluginError, registry};
use crate::Command;
use crate::components::Expansion;
use crate::workspace::Workspace;

/// The active package `plugin`, with a process, or why not.
fn package(plugin: &str) -> Result<(&'static Package, &'static super::Manifest), String> {
    let r = registry();
    match r.active_package(plugin) {
        Some((p, m)) if p.process().is_some() => Ok((p, m)),
        Some(_) => Err(format!("plugin '{plugin}' has no process to run")),
        None => Err(match r.package(plugin) {
            Some(p) if !p.enabled => format!("plugin '{plugin}' is disabled"),
            Some(p) => format!(
                "plugin '{plugin}' is not loaded: {}",
                p.error.as_deref().unwrap_or("unknown error")
            ),
            None => format!("plugin '{plugin}' is not installed"),
        }),
    }
}

fn ask(p: &Package, req: Value) -> Result<Value, String> {
    p.process()
        .expect("checked by package()")
        .request(req)
        .map_err(|e| match e {
            PluginError::Reply(e) | PluginError::Process(e) => e,
        })
}

/// The commands of a reply, refusing those a plugin may not send: components, generators.
fn commands(who: &str, reply: &Value) -> Result<Vec<Command>, String> {
    let list = reply
        .get("commands")
        .cloned()
        .ok_or_else(|| format!("{who}: the reply has no `commands`"))?;
    let cmds: Vec<Command> = serde_json::from_value(list)
        .map_err(|e| format!("{who}: a command of the reply is not valid: {e}"))?;
    if let Some(c) = cmds.iter().find(|c| {
        matches!(
            c,
            Command::CreateComponent { .. }
                | Command::DeleteComponent { .. }
                | Command::Generate { .. }
        )
    }) {
        return Err(format!(
            "{who}: a plugin may not send `{}` commands",
            c.op_name()
        ));
    }
    Ok(cmds)
}

fn names(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(str::to_string))
        .collect()
}

/// The commands that build plugin component `component` of `plugin`, named `name`.
#[allow(clippy::too_many_arguments)]
pub fn expand_component(
    m: &Model,
    ws: &Workspace,
    plugin: &str,
    component: &str,
    members: &[String],
    points: &[[f64; 3]],
    params: &Map<String, Value>,
    name: &str,
) -> Result<Expansion, String> {
    let (p, manifest) = package(plugin)?;
    let who = format!("{plugin}:{component}");
    let decl = manifest
        .component(component)
        .ok_or_else(|| format!("plugin '{plugin}' has no component '{component}'"))?;
    let params =
        super::manifest::fill_params(&decl.params, params).map_err(|e| format!("{who}: {e}"))?;
    let reply = ask(
        p,
        json!({
            "method": "expand_component",
            "component": component,
            "params": params,
            "name": name,
            "picks": {"members": members, "points": points},
            "workspace": ws.id,
            "model": m,
        }),
    )?;
    let commands = commands(&who, &reply)?;
    let parts = names(reply.get("parts"));
    if parts.is_empty() {
        return Err(format!("{who}: the reply names no parts"));
    }
    Ok(Expansion {
        commands,
        parts,
        non_structural: names(reply.get("non_structural")),
    })
}

/// The file exporter `exporter` of `plugin` writes for the session's model, with extension
/// `extension` (no dot): the analysis and the checks go with the model when the exporter
/// `needs` them.
pub fn export(
    s: &mut crate::Session,
    plugin: &str,
    exporter: &str,
    extension: &str,
) -> Result<Vec<u8>, String> {
    let (p, manifest) = package(plugin)?;
    let who = format!("{plugin}:{exporter}");
    let decl = manifest
        .exporter(exporter)
        .ok_or_else(|| format!("plugin '{plugin}' has no exporter '{exporter}'"))?;
    let needs = |what: &str| decl.needs.iter().any(|n| n == what);
    let mut req = json!({
        "method": "export",
        "exporter": exporter,
        "extension": extension.trim_start_matches('.').to_ascii_lowercase(),
        "workspace": s.workspace().legacy_id,
        "environment": s.workspace().id,
        "model": s.model(),
    });
    if needs("analysis") {
        req["analysis"] = serde_json::to_value(s.analyze()).map_err(|e| e.to_string())?;
    }
    if needs("checks") {
        req["checks"] = serde_json::to_value(s.check_all()).map_err(|e| e.to_string())?;
    }
    let reply = ask(p, req)?;
    if let Some(t) = reply.get("text").and_then(Value::as_str) {
        return Ok(t.as_bytes().to_vec());
    }
    if let Some(b) = reply.get("base64").and_then(Value::as_str) {
        return base64(b).ok_or_else(|| format!("{who}: `base64` of the reply is not valid"));
    }
    Err(format!("{who}: the reply has no `text` or `base64`"))
}

/// Standard base64 (padding and whitespace allowed).
fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The commands generator `generator` of `plugin` returns for `params` and `selection`.
pub fn generate(
    m: &Model,
    ws: &Workspace,
    plugin: &str,
    generator: &str,
    params: &Map<String, Value>,
    selection: &[String],
) -> Result<Vec<Command>, String> {
    let (p, manifest) = package(plugin)?;
    let who = format!("{plugin}:{generator}");
    let decl = manifest
        .generator(generator)
        .ok_or_else(|| format!("plugin '{plugin}' has no generator '{generator}'"))?;
    let params =
        super::manifest::fill_params(&decl.params, params).map_err(|e| format!("{who}: {e}"))?;
    let reply = ask(
        p,
        json!({
            "method": "generate",
            "generator": generator,
            "params": params,
            "selection": selection,
            "workspace": ws.id,
            "model": m,
        }),
    )?;
    commands(&who, &reply)
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_decodes() {
        assert_eq!(super::base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(super::base64("aGVsbG8gd29ybGQ").unwrap(), b"hello world");
        assert_eq!(super::base64("").unwrap(), b"");
        assert!(super::base64("a*b").is_none());
    }
}
