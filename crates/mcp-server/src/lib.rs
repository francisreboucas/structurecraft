//! MCP server (JSON-RPC 2.0 over stdio, line-delimited messages).
//!
//! A deliberately minimal in-house implementation: the protocol is small and this avoids coupling
//! the contract to an evolving SDK. Migrating to the official Rust SDK (`rmcp`) means replacing
//! this adapter — `app-api` does not change.
//!
//! Governance (see `app_api::AgentMode`):
//! - every mutation goes through `propose_changes` (dry-run + diff + validation + token);
//! - `commit_proposal` only works in `autonomous` mode; in `propose` a human applies;
//! - authorship `agent:<clientInfo.name>` goes to the journal; the approving human becomes `author`.

use app_api::core_bim::{Author, Id, Origin};
use app_api::i18n::Formatter;
use app_api::{ApiError, Command, ExecContext, Session, report};
use serde_json::{Value, json};
use std::borrow::BorrowMut;
use std::io::{BufRead, Write};

pub mod host;

pub const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// MCP server over a session it owns (`stcad mcp`) or borrows (the app hosting agents, see
/// [`host`]): `S` is `Session` or `&mut Session`.
pub struct McpServer<S: BorrowMut<Session> = Session> {
    session: S,
    fmt: Formatter,
    client: ClientState,
}

/// What the server remembers about its client between requests.
#[derive(Debug, Clone)]
pub struct ClientState {
    author: Author,
    /// Resource URIs the client subscribed to (`resources/subscribe`).
    subscriptions: std::collections::BTreeSet<String>,
    /// Model revision and pending proposals last reported, to detect changes.
    seen: (u64, usize),
}

impl ClientState {
    pub fn new(session: &Session) -> Self {
        ClientState {
            author: Author::Agent {
                model: "unknown-agent".into(),
                session: Id::new().short(),
            },
            subscriptions: Default::default(),
            seen: (
                session.model().revision,
                session.summary().pending_proposals.len(),
            ),
        }
    }
    pub fn has_subscriptions(&self) -> bool {
        !self.subscriptions.is_empty()
    }
}

enum ToolError {
    /// Protocol error (JSON-RPC): unknown tool/arguments.
    Protocol(i64, String),
    /// Execution error reported to the model (`isError: true`) so it can fix it and retry.
    Exec(String),
}

impl From<ApiError> for ToolError {
    fn from(e: ApiError) -> Self {
        ToolError::Exec(e.to_string())
    }
}

fn text_result(text: String, structured: Value) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "structuredContent": structured, "isError": false })
}

fn arg_str<'a>(args: &'a Value, k: &str) -> Result<&'a str, ToolError> {
    args.get(k)
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::Protocol(-32602, format!("missing string argument '{k}'")))
}

impl<S: BorrowMut<Session>> McpServer<S> {
    pub fn new(session: S, fmt: Formatter) -> Self {
        let client = ClientState::new(session.borrow());
        Self {
            session,
            fmt,
            client,
        }
    }

    /// A server for one request of a client whose state is kept elsewhere (the app's host).
    pub fn with_client(session: S, fmt: Formatter, client: ClientState) -> Self {
        Self {
            session,
            fmt,
            client,
        }
    }

    pub fn into_client(self) -> ClientState {
        self.client
    }

    fn ctx(&self, intent: &str) -> ExecContext {
        ExecContext {
            author: self.client.author.clone(),
            origin: Origin::Mcp,
            intent: intent.to_string(),
        }
    }

    /// Handles a JSON-RPC message. `None` for notifications.
    pub fn handle(&mut self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(json!({}));
        let id = id?; // notifications (initialized, cancelled…) get no response

        // Sync with external edits (CLI/GUI) before each request.
        let _ = self.session.borrow_mut().refresh();

        let result: Result<Value, (i64, String)> = match method {
            "initialize" => Ok(self.initialize(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tool_defs(self.session.borrow()) })),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                match self.call_tool(name, &args) {
                    Ok(v) => Ok(v),
                    Err(ToolError::Exec(e)) => {
                        Ok(json!({ "content": [{ "type": "text", "text": e }], "isError": true }))
                    }
                    Err(ToolError::Protocol(code, e)) => Err((code, e)),
                }
            }
            "resources/list" => Ok(json!({ "resources": resource_defs(self.session.borrow()) })),
            "resources/subscribe" => {
                let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
                if uri.starts_with("structurecraft://") {
                    self.client.subscriptions.insert(uri.to_string());
                    Ok(json!({}))
                } else {
                    Err((-32602, format!("unknown resource: {uri}")))
                }
            }
            "resources/unsubscribe" => {
                let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
                self.client.subscriptions.remove(uri);
                Ok(json!({}))
            }
            "resources/read" => {
                self.read_resource(params.get("uri").and_then(Value::as_str).unwrap_or(""))
            }
            "prompts/list" => Ok(json!({ "prompts": prompt_defs() })),
            "prompts/get" => get_prompt(&params, &self.fmt),
            _ => Err((-32601, format!("method not found: {method}"))),
        };
        Some(match result {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            Err((code, message)) => {
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
            }
        })
    }

    fn initialize(&mut self, params: &Value) -> Value {
        let client = params.get("clientInfo");
        let name = client
            .and_then(|c| c.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("unknown-agent");
        self.client.author = Author::Agent {
            model: name.to_string(),
            session: Id::new().short(),
        };
        let requested = params
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or("");
        let version = PROTOCOL_VERSIONS
            .iter()
            .find(|v| **v == requested)
            .unwrap_or(&PROTOCOL_VERSIONS[0]);
        json!({
            "protocolVersion": version,
            "capabilities": { "tools": {}, "resources": { "subscribe": true, "listChanged": false }, "prompts": {} },
            "serverInfo": { "name": "structurecraft", "version": env!("CARGO_PKG_VERSION") },
            "instructions": format!(
                "StructureCraft structural BIM model '{}'. Units are SI (m, N, N/m, Pa). \
                 Read before writing: get_model_summary, list_elements, list_catalog. \
                 All changes go through propose_changes (dry-run with diff and validation). \
                 Agent mode: {:?}. In 'Propose' mode you cannot commit: show the diff and token \
                 to the user, who applies it. Never claim a change was applied unless commit_proposal succeeded. \
                 Design checks use simplified assumptions listed in each result: always report them.",
                self.session.borrow().model().info.name, self.session.borrow().policy.agent_mode
            )
        })
    }

    fn call_tool(&mut self, name: &str, args: &Value) -> Result<Value, ToolError> {
        let f = self.fmt;
        match name {
            "get_model_summary" => {
                let s = self.session.borrow().summary();
                Ok(text_result(
                    serde_json::to_string_pretty(&s).unwrap_or_default(),
                    json!(s),
                ))
            }
            "list_elements" => {
                let cat = args.get("category").and_then(Value::as_str);
                let items: Vec<_> = self
                    .session
                    .borrow()
                    .elements()
                    .into_iter()
                    .filter(|e| cat.is_none_or(|c| e.category == c))
                    .collect();
                Ok(text_result(
                    serde_json::to_string_pretty(&items).unwrap_or_default(),
                    json!({ "items": items }),
                ))
            }
            "list_catalog" => {
                let v = catalog_json(self.session.borrow());
                Ok(text_result(v.to_string(), v))
            }
            "list_plugins" => {
                let locale = self.session.borrow().model().info.locale.clone();
                let v = app_api::plugins::registry().to_json(&locale);
                Ok(text_result(v.to_string(), v))
            }
            "list_loads" => {
                let s = self.session.borrow();
                let element = args
                    .get("element")
                    .and_then(Value::as_str)
                    .map(|e| s.model().resolve(e))
                    .transpose()
                    .map_err(|e| ToolError::Exec(e.to_string()))?;
                let case = args.get("case").and_then(Value::as_str);
                let items = report::load_views(s.model(), element, case, &f);
                Ok(text_result(
                    report::loads_table(&items, &f),
                    json!({ "items": items }),
                ))
            }
            "list_annotations" => {
                let s = self.session.borrow();
                let view = args
                    .get("view")
                    .filter(|v| !v.is_null())
                    .map(|v| {
                        serde_json::from_value(v.clone())
                            .map_err(|e| e.to_string())
                            .and_then(|v| app_api::resolve_view(s.model(), &v))
                    })
                    .transpose()
                    .map_err(|e| ToolError::Exec(format!("view: {e}")))?;
                let items = app_api::annotation_views(s.model(), view, &f);
                Ok(text_result(
                    serde_json::to_string_pretty(&items).unwrap_or_default(),
                    json!({ "items": items }),
                ))
            }
            "list_sheets" => {
                let s = self.session.borrow();
                let today = app_api::sheets::today();
                let cx = app_api::deliverables::sheets::Context {
                    fmt: &f,
                    today: &today,
                    images: true,
                };
                let items = app_api::deliverables::sheets::list(s.model(), &cx);
                Ok(text_result(
                    serde_json::to_string_pretty(&items).unwrap_or_default(),
                    json!({ "items": items }),
                ))
            }
            "validate_model" => {
                let issues = self.session.borrow().validate();
                Ok(text_result(
                    report::issues_text(&issues, &f),
                    json!({ "issues": issues }),
                ))
            }
            "propose_changes" => {
                let intent = arg_str(args, "intent")?;
                let cmds: Vec<Command> =
                    serde_json::from_value(args.get("commands").cloned().unwrap_or(json!([])))
                        .map_err(|e| ToolError::Exec(format!("invalid commands: {e}")))?;
                if cmds.is_empty() {
                    return Err(ToolError::Exec("commands must not be empty".into()));
                }
                let c = self.ctx(intent);
                let p = self.session.borrow_mut().preview(&cmds, &c)?;
                let mut text = format!(
                    "Proposal {} (base rev {}, stored: {}):\n{}\n",
                    p.token,
                    p.base_revision,
                    p.stored,
                    p.diff.join("\n")
                );
                if !p.new_errors.is_empty() {
                    text += &format!(
                        "\nWould introduce errors:\n{}",
                        report::issues_text(&p.new_errors, &f)
                    );
                }
                Ok(text_result(
                    text,
                    json!({ "token": p.token, "stored": p.stored, "base_revision": p.base_revision,
                            "diff": p.diff, "new_errors": p.new_errors }),
                ))
            }
            "commit_proposal" => {
                let token = arg_str(args, "token")?;
                let intent = self
                    .session
                    .borrow()
                    .proposal(token)
                    .map(|p| p.intent.clone())
                    .unwrap_or_default();
                let c = self.ctx(&intent);
                let out = self.session.borrow_mut().commit_proposal(token, &c)?;
                Ok(text_result(
                    format!("Committed rev {} ({})", out.revision, out.tx),
                    json!(out),
                ))
            }
            "list_proposals" => {
                let p = self.session.borrow().proposals();
                Ok(text_result(
                    serde_json::to_string_pretty(&p).unwrap_or_default(),
                    json!({ "items": p }),
                ))
            }
            "run_analysis" => {
                if let Some(sv) = args.get("solver").and_then(Value::as_str) {
                    let kind = sv
                        .parse::<app_api::SolverKind>()
                        .map_err(|e| ToolError::Protocol(-32602, e))?;
                    self.session.borrow_mut().set_solver(kind);
                }
                if let Some(v) = args.get("slabs").and_then(Value::as_str) {
                    let slabs = v
                        .parse::<app_api::SlabModel>()
                        .map_err(|e| ToolError::Protocol(-32602, e))?;
                    self.session.borrow_mut().set_slab_model(slabs);
                }
                let r = self.session.borrow_mut().analyze().clone();
                let text = report::analysis_table(&r, self.session.borrow().model(), &f);
                Ok(text_result(text, json!(r)))
            }
            "run_buckling" => {
                let modes = match args.get("modes") {
                    None => 3,
                    Some(v) => v.as_u64().filter(|m| (1..=50).contains(m)).ok_or_else(|| {
                        ToolError::Protocol(-32602, "modes: a whole number from 1 to 50".into())
                    })? as usize,
                };
                let mut r = self.session.borrow().buckling(modes);
                // the shapes are for drawing: far too long for an answer
                r.clear_shapes();
                Ok(text_result(report::buckling_table(&r), json!(r)))
            }
            "run_design_checks" => {
                let code = arg_str(args, "code")?;
                let only_failing = args
                    .get("only_failing")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let mut checks = self.session.borrow_mut().check(code)?;
                if only_failing {
                    checks.retain(|c| c.status == app_api::CheckStatus::Fail);
                }
                Ok(text_result(
                    report::checks_table(&checks, &f),
                    json!({ "items": checks }),
                ))
            }
            "design_reinforcement" => {
                let code = arg_str(args, "code")?;
                let d = app_api::detailing::design(self.session.borrow_mut(), code)?;
                let c = self.ctx(&format!("design reinforcement ({code})"));
                let p = self.session.borrow_mut().preview(&d.commands, &c)?;
                let mut text = d.designed.join(
                    "
",
                );
                if !d.unresolved.is_empty() {
                    text += &format!(
                        "
not resolved:
{}",
                        d.unresolved.join(
                            "
"
                        )
                    );
                }
                Ok(text_result(
                    text,
                    json!({ "proposal": p, "designed": d.designed, "unresolved": d.unresolved }),
                ))
            }
            "material_list" => {
                let m = app_api::bom::material_list(self.session.borrow().model());
                Ok(text_result(app_api::bom::material_text(&m, &f), json!(m)))
            }
            "section_properties" => {
                #[derive(serde::Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args {
                    outline: Vec<[f64; 2]>,
                    #[serde(default)]
                    holes: Vec<Vec<[f64; 2]>>,
                }
                let a: Args = serde_json::from_value(args.clone())
                    .map_err(|e| ToolError::Protocol(-32602, e.to_string()))?;
                let r = app_api::section_props::of_outline(&a.outline, &a.holes)?;
                Ok(text_result(app_api::section_props::text(&r), json!(r)))
            }
            "find_clashes" => {
                let tolerance = args
                    .get("tolerance")
                    .and_then(Value::as_f64)
                    .filter(|t| *t >= 0.0)
                    .unwrap_or(app_api::clash::DEFAULT_TOLERANCE);
                let r = app_api::clash::clashes(self.session.borrow().model(), tolerance);
                Ok(text_result(app_api::clash::clash_text(&r, &f), json!(r)))
            }
            "bar_schedule" => {
                let session = self.session.borrow();
                let m = session.model();
                let per_element = args
                    .get("per_element")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let rows = match args.get("element").and_then(Value::as_str) {
                    Some(el) => {
                        let id = m.resolve(el).map_err(|e| ToolError::Exec(e.to_string()))?;
                        app_api::schedule::element_schedule(m, &m.elements[&id], per_element)
                    }
                    None => app_api::schedule::bending_schedule(m, per_element),
                };
                let waste = args.get("waste").and_then(Value::as_f64).unwrap_or(0.0);
                let summary = app_api::schedule::steel_summary(m, &rows, waste);
                let issues = session.summary().reinforcement_issues;
                let mut text = app_api::schedule::schedule_text(&rows, &summary);
                for i in &issues {
                    text += &format!("! {i}\n");
                }
                Ok(text_result(
                    text,
                    json!({ "marks": rows, "summary": summary, "issues": issues }),
                ))
            }
            "explain_check" => {
                let element = arg_str(args, "element")?;
                let code = args.get("code").and_then(Value::as_str);
                let checks = self.session.borrow_mut().explain(element, code)?;
                let text = checks
                    .iter()
                    .map(|c| report::explain_text(c, &f))
                    .collect::<Vec<_>>()
                    .join("\n");
                Ok(text_result(text, json!({ "items": checks })))
            }
            _ => Err(ToolError::Protocol(-32602, format!("unknown tool: {name}"))),
        }
    }

    fn read_resource(&mut self, uri: &str) -> Result<Value, (i64, String)> {
        let body: Value = match uri {
            "structurecraft://model/summary" => json!(self.session.borrow().summary()),
            "structurecraft://model/elements" => json!(self.session.borrow().elements()),
            "structurecraft://model/loads" => json!(report::load_views(
                self.session.borrow().model(),
                None,
                None,
                &self.fmt
            )),
            "structurecraft://proposals" => json!(self.session.borrow().proposals()),
            "structurecraft://catalog" => catalog_json(self.session.borrow()),
            "structurecraft://audit/journal" => {
                let j: Vec<Value> = self
                    .session
                    .borrow()
                    .document()
                    .journal
                    .iter()
                    .rev()
                    .take(100)
                    .map(|t| json!({ "meta": t.meta, "ops": t.ops.len() }))
                    .collect();
                json!(j)
            }
            "structurecraft://results/analysis" => json!(self.session.borrow_mut().analyze()),
            u if u.starts_with("structurecraft://results/checks/") => {
                let code = &u["structurecraft://results/checks/".len()..];
                json!(
                    self.session
                        .borrow_mut()
                        .check(code)
                        .map_err(|e| (-32602, e.to_string()))?
                )
            }
            _ => return Err((-32002, format!("resource not found: {uri}"))),
        };
        Ok(
            json!({ "contents": [{ "uri": uri, "mimeType": "application/json",
                                   "text": serde_json::to_string_pretty(&body).unwrap_or_default() }] }),
        )
    }

    /// `notifications/resources/updated` for the subscribed resources when the project changed
    /// since the last call: a new revision (an edit from the app, the CLI, another agent or this
    /// server) or a different set of pending proposals.
    pub fn pending_notifications(&mut self) -> Vec<Value> {
        let _ = self.session.borrow_mut().refresh();
        let now = (
            self.session.borrow().model().revision,
            self.session.borrow().summary().pending_proposals.len(),
        );
        if now == self.client.seen {
            return vec![];
        }
        let model_changed = now.0 != self.client.seen.0;
        self.client.seen = now;
        self.client
            .subscriptions
            .iter()
            .filter(|uri| model_changed || uri.as_str() == "structurecraft://proposals")
            .map(|uri| {
                json!({ "jsonrpc": "2.0", "method": "notifications/resources/updated",
                        "params": { "uri": uri } })
            })
            .collect()
    }

    /// Stdio loop. stdout is reserved for the protocol; logs go to stderr. Requests are read on
    /// a thread so the project can be watched between them (every 500 ms) for subscriptions.
    pub fn run_stdio(mut self) -> std::io::Result<()> {
        let mut stdout = std::io::stdout();
        eprintln!(
            "structurecraft MCP server ready (mode: {:?})",
            self.session.borrow().policy.agent_mode
        );
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        loop {
            match rx.recv_timeout(std::time::Duration::from_millis(500)) {
                Ok(line) => {
                    if line.trim().is_empty() {
                        continue;
                    }
                    let resp = match serde_json::from_str::<Value>(&line) {
                        Ok(msg) => self.handle(&msg),
                        Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null,
                                                "error": { "code": -32700, "message": format!("parse error: {e}") } })),
                    };
                    if let Some(r) = resp {
                        writeln!(stdout, "{r}")?;
                        stdout.flush()?;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if !self.client.subscriptions.is_empty() {
                for n in self.pending_notifications() {
                    writeln!(stdout, "{n}")?;
                    stdout.flush()?;
                }
            }
        }
        Ok(())
    }
}

fn catalog_json(s: &Session) -> Value {
    let mut v = app_api::workspace::catalog_json(s.workspace());
    v["components"] = app_api::components::catalog_json();
    v["note"] = json!(
        "Steel members use section {type:'catalog', designation} or {type:'parametric', family, …} (dimensions in m; only welded_i is design-checked, the other families report check.not_covered). Concrete members use {type:'rectangular', b, h} in meters. Plates come from plate_series, a catalog of structural plates (designation, thickness, mass, sizes, grades): create_plate with the thickness of one, and connections with \"plate\": \"CH 25\" (the piece keeps its own size); others give a validate warning. Connection bolts: a standard and diameter from bolt_series (use 'bolt' for shear tabs and end plates, 'anchor' for base plates; others give a validate warning). Connection templates: shear_tab, end_plate, clip_angle, seat_angle, gusset_plate, rod_end, bolted_splice, welded_splice, base_plate (anchor_shape straight|j_hook|l_hook|headed, optional welded stiffeners), anchor_plate; one connection per member end. Shear tabs, end plates and clip angles size themselves from the beam: omit their sizes (or give \"auto\") and they follow it when its section changes; change one in place with set_connection (a merge patch: {\"op\":\"set_connection\",\"connection\":\"CN1\",\"params\":{\"bolts\":{\"rows\":4},\"plate_thickness\":\"auto\"}}), where a number fixes a value and \"auto\" returns it to the beam. Assemblies (components: x_bracing, tension_rods, stair, guardrail, cladding with a designation of panel_series) are built by create_component and removed by delete_component; to edit one, delete and create it under the same name in one batch."
    );
    v
}

fn tool_defs(s: &Session) -> Value {
    let ro = json!({ "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true });
    let empty = json!({ "type": "object", "properties": {} });
    let codes = s.codes().ids();
    let command = app_api::command_schema();
    json!([
        { "name": "get_model_summary", "title": "Model summary",
          "description": "Project name, revision, levels, element counts, load cases (with their nature, NBR 8681 category and factor overrides in load_case_details), load combination settings and the notes on them (combination_notes, i18n keys), pending proposals, last change and authorship.",
          "inputSchema": empty, "annotations": ro },
        { "name": "list_elements", "title": "List elements",
          "description": "Physical elements with id, mark (name), category, material, section, length and level; connections also with their params, whose auto list names the values that follow the supported member.",
          "inputSchema": { "type": "object", "properties": { "category": { "type": "string", "description": "beam | column | brace | wall | slab | footing | strip_footing | pile_cap | pile | plate | connection:<template>" } } },
          "annotations": ro },
        { "name": "list_loads", "title": "List loads",
          "description": "Loads of every family (member, nodal, imposed displacement, panel) with their id, case, target, a description in words and the stored record in SI units. Use the id with delete_load; optionally only those on one element or of one case.",
          "inputSchema": { "type": "object", "properties": {
              "element": { "type": "string", "description": "Mark (e.g. 'B101'), UUID or UUID prefix of a member, slab or wall" },
              "case": { "type": "string", "description": "Load case id, e.g. 'Q'" } } },
          "annotations": ro },
        { "name": "list_annotations", "title": "List annotations",
          "description": "Dimensions, texts and tags of the plans and elevations (RFC 0016): id, view, what each writes now (a dimension's value measured from the model in value, m), text height on paper (mm), the view's scale, and its state: attached, free, loose (something it held on to is gone) or hidden (a tag whose element does not show in the view). Use the id with set_annotation and delete_annotation.",
          "inputSchema": { "type": "object", "properties": {
              "view": { "type": "object", "description": "Only those of one view: {\"plan\": level} or {\"elevation\": grid line}, by name or id" } } },
          "annotations": ro },
        { "name": "list_sheets", "title": "List sheets",
          "description": "Drawing sheets (RFC 0017) in the order of the set: number, title, paper, title block, revision, what is placed on each with its id, scale, position and size (mm of paper from the lower left corner), and what is wrong with it (outside the frame, over the title block or another drawing, variables left blank, cut texts, rows of a table on no sheet). Use the item's id with set_sheet_item and remove_from_sheet.",
          "inputSchema": empty, "annotations": ro },
        { "name": "list_catalog", "title": "Catalogs",
          "description": "Valid steel profiles, steel grades and concrete classes. Call before proposing members.",
          "inputSchema": empty, "annotations": ro },
        { "name": "list_plugins", "title": "Plugins",
          "description": "Installed plugin packages (RFC 0009): status and what each provides (design codes, catalogs, components, generators, exporters) with the parameters of its components and generators. Read-only: plugins are installed by people, not agents.",
          "inputSchema": empty, "annotations": ro },
        { "name": "validate_model", "title": "Validate model",
          "description": "Geometric/referential consistency issues of the current model.",
          "inputSchema": empty, "annotations": ro },
        { "name": "propose_changes", "title": "Propose changes (dry-run)",
          "description": "Plans and validates a batch of commands WITHOUT changing the model. Returns a human-readable diff, consistency errors it would introduce and a token. Units SI (m, N/m). Element refs accept mark (e.g. 'B101'), UUID or UUID prefix, including elements created earlier in the same batch. Example command: {\"op\":\"create_member\",\"kind\":\"beam\",\"start\":[0,0,3],\"end\":[6,0,3],\"material\":\"A572-50\",\"section\":{\"type\":\"catalog\",\"designation\":\"W250x25.3\"},\"name\":\"B101\"}; {\"op\":\"add_member_load\",\"element\":\"B101\",\"case\":\"Q\",\"q\":5000}; member loads (positions a, b in m from the member's i end: the start of beams, the base of columns): point {\"op\":\"add_member_load\",\"element\":\"B101\",\"case\":\"Q\",\"kind\":\"point\",\"q\":20000,\"a\":2.5}, partial or triangular {\"op\":\"add_member_load\",\"element\":\"B101\",\"case\":\"G\",\"kind\":\"trapezoidal\",\"q\":0,\"q2\":8000,\"b\":3}, moment about an axis {\"op\":\"add_member_load\",\"element\":\"B101\",\"case\":\"Q\",\"kind\":\"moment\",\"q\":15000,\"a\":2,\"direction\":\"local_z\"}, snow per horizontal length on a rafter {\"op\":\"add_member_load\",\"element\":\"R1\",\"case\":\"Q\",\"q\":1200,\"projected\":true} (directions: gravity, x, y, z, local_x, local_y, local_z); temperature in K (uniform dt, positive warming; dt_y = T(+y face) − T(−y face) across the depth, dt_z across the width; α from the material) in a case of category temperature {\"op\":\"create_load_case\",\"id\":\"T\",\"nature\":\"variable\",\"category\":\"temperature\"} then {\"op\":\"add_member_load\",\"element\":\"B101\",\"case\":\"T\",\"kind\":\"temperature\",\"dt\":15,\"dt_y\":-10}; a support settlement or rotation at a column base (m, rad, global) in a case of category indirect {\"op\":\"create_load_case\",\"id\":\"R\",\"nature\":\"permanent\",\"category\":\"indirect\"} then {\"op\":\"add_imposed_displacement\",\"position\":[6,0,0],\"case\":\"R\",\"translation\":[0,0,-0.01],\"rotation\":[0,0,0]}; loads on slabs and walls (points are panel coordinates in m: [x, y] in plan on a slab, [s, z] on a wall with s along its base line from its start and z the elevation; direction normal by default: down on a slab, the wall's local z): a point {\"op\":\"add_panel_load\",\"element\":\"L1\",\"case\":\"Q\",\"kind\":\"point\",\"q\":10000,\"points\":[[2.5,2]]}, a line (N/m) {\"op\":\"add_panel_load\",\"element\":\"L1\",\"case\":\"G\",\"kind\":\"line\",\"q\":5000,\"points\":[[0,2],[6,2]]}, a pressure (Pa) on a polygon {\"op\":\"add_panel_load\",\"element\":\"L1\",\"case\":\"Q\",\"q\":3000,\"points\":[[0,0],[2,0],[2,1.5],[0,1.5]]} or the whole panel {\"op\":\"add_panel_load\",\"element\":\"L1\",\"case\":\"Q\",\"q\":1500}, water or soil on a wall p = q + gamma·(z0 − z) below z0 {\"op\":\"add_panel_load\",\"element\":\"PAR1\",\"case\":\"H\",\"kind\":\"hydrostatic\",\"gamma\":10000,\"z0\":3}, temperature (K) {\"op\":\"add_panel_load\",\"element\":\"L1\",\"case\":\"T\",\"kind\":\"temperature\",\"dt\":15,\"dt_t\":10}; delete with {\"op\":\"delete_load\",\"load\":\"<id from list_loads>\"}; grid lines: {\"op\":\"create_grid_line\",\"name\":\"A\",\"direction\":\"y\",\"offset\":0} (x lines are numbered and sit at an X coordinate, y lines are lettered and sit at a Y coordinate); section rotation: {\"op\":\"set_rotation\",\"element\":\"C1\",\"degrees\":90} (at 0 a column's depth is along Y, a beam's is vertical); wind: {\"op\":\"create_load_case\",\"id\":\"W1\",\"nature\":\"wind\",\"exclusive_group\":\"wind\"} (cases of one exclusive_group never act together: give the directions of the wind the same one) then {\"op\":\"add_member_load\",\"element\":\"C1\",\"case\":\"W1\",\"q\":1500,\"direction\":\"x\"} or {\"op\":\"add_nodal_load\",\"position\":[0,0,3],\"case\":\"W1\",\"force\":[5000,0,0]}; hinges: {\"op\":\"set_releases\",\"element\":\"B101\",\"releases\":{\"start\":{\"major\":true,\"minor\":true},\"end\":{\"major\":true,\"minor\":true}}}; a load case with its NBR 8681 category (the row of the tables, which must fit the nature): {\"op\":\"create_load_case\",\"id\":\"G1\",\"nature\":\"permanent\",\"category\":\"self_weight_cast\"}, edited with {\"op\":\"update_load_case\",\"id\":\"Q\",\"category\":\"residential\",\"psi2\":0.3} (\"clear\":[\"psi2\"] goes back to the table value); combination settings: {\"op\":\"set_combination_settings\",\"nbr8681\":{\"approach\":\"grouped\"}}; detailing settings (RFC 0010; bolt system inch or metric, default bolt and anchor rod from the workspace series, 3D level of detail schematic or detailed; null returns to the workspace default): {\"op\":\"set_detailing_settings\",\"bolt_system\":\"metric\",\"bolt\":\"ASTM A325M\"}; concrete detailing (RFC 0011; keys merge, null returns one to its default): {\"op\":\"set_detailing_settings\",\"concrete\":{\"marks\":\"per_element\",\"lap_stagger\":\"half\",\"stirrup_hooks\":\"135\",\"slab_top_bars\":{\"rule\":\"span_fraction\",\"fraction\":0.25}}}; a concrete design names its bar grade from the rebar series (\"CA-50\", \"CA-60\", \"Grade 60\", \"B500\", \"Fe 500\") with \"grade\" and optionally \"stirrup_grade\" / \"tie_grade\" in its concrete.* extension; a bolt in a connection takes optional condition (N, X threads excluded, SC), washers (none, head, nut, both), lock_nut and a fixed length, and a bolt group takes hole ({\"type\":\"long_slot\",\"direction\":\"across\"}) and head (first or second); welds of connections: {\"type\":\"fillet\",\"throat\":0.005,\"length\":0.2} with optional sides (one, both), around, intermittent ({\"length\":0.05,\"pitch\":0.15}) and site; {\"type\":\"full_penetration\",\"length\":0.2,\"prep\":{\"shape\":\"single_bevel\"}} and {\"type\":\"partial_penetration\",\"throat\":0.006,\"length\":0.2,\"prep\":{\"shape\":\"single_v\"}}; annotations of plans and elevations (RFC 0016; coordinates in the view, m: [x, y] in plans, [y, z] in the elevation of an x line, [x, z] in that of a y line; sizes in mm on paper): a dimension, always measured from the model, {\"op\":\"create_dimension\",\"view\":{\"plan\":\"L1\"},\"a\":{\"on\":\"grid\",\"grid\":\"1\",\"at\":[0,-1]},\"b\":{\"on\":\"grid\",\"grid\":\"2\",\"at\":[6,-1]},\"direction\":\"horizontal\",\"offset\":-1} (points: member_end, grid, grid_crossing, grid_level, level, point), a text {\"op\":\"create_text\",\"view\":{\"elevation\":\"A\"},\"at\":[1,2],\"text\":\"See detail 3\",\"leader\":{\"on\":\"member_end\",\"element\":\"B101\",\"end\":\"start\"}}, an element's tag {\"op\":\"create_tag\",\"view\":{\"plan\":\"L1\"},\"element\":\"B101\",\"fields\":[\"name\",\"section\"]}, the scale that sizes them {\"op\":\"set_view_scale\",\"view\":{\"plan\":\"L1\"},\"scale\":50}; drawing sheets (RFC 0017; mm of paper from the lower left corner): {\"op\":\"create_sheet\",\"number\":\"S-001\",\"title\":\"Level 1\",\"format\":\"A1\",\"title_block\":\"iso-180\"} then {\"op\":\"place_on_sheet\",\"sheet\":\"S-001\",\"content\":{\"view\":{\"plan\":\"L1\"},\"scale\":50},\"at\":[30,150]} (or \"detail\" of an element, \"table\" bending_schedule, material_list or sheet_index, \"note\", \"image\"); a whole first set {\"op\":\"generate_sheets\",\"details\":[\"B101\"],\"tables\":[\"bending_schedule\"]}; a revision on several {\"op\":\"add_sheet_revision\",\"sheets\":[\"S-001\"],\"code\":\"A\",\"date\":\"2026-12-17\",\"description\":\"Issued\"}; installed plugins (see list_plugins) add generators {\"op\":\"generate\",\"plugin\":\"demo-truss\",\"generator\":\"portal\",\"params\":{\"span\":20}} and components {\"op\":\"create_component\",\"spec\":{\"component\":\"plugin\",\"plugin\":\"demo-truss\",\"id\":\"warren\",\"points\":[[0,0,6],[12,0,6]],\"params\":{\"depth\":1.2}}}.",
          "inputSchema": { "type": "object", "required": ["intent", "commands"], "properties": {
              "intent": { "type": "string", "description": "Why: recorded in the audit journal." },
              "commands": { "type": "array", "minItems": 1, "items": command } } },
          "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false } },
        { "name": "commit_proposal", "title": "Commit proposal",
          "description": "Applies a stored proposal. Only allowed when the server runs in 'autonomous' mode and the proposal introduces no consistency errors; otherwise a human must apply it.",
          "inputSchema": { "type": "object", "required": ["token"], "properties": { "token": { "type": "string" } } },
          "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false } },
        { "name": "list_proposals", "title": "Pending proposals",
          "description": "Pending proposals with author and staleness.", "inputSchema": empty, "annotations": ro },
        { "name": "run_analysis", "title": "Run analysis",
          "description": "Derives the analytical model and solves all load combinations with the linear 3D frame solver (fixed column bases by default) or the didactic simple-span solver. Does not change the model. Results include internal-force stations along each member and warnings such as mechanisms (missing supports).",
          "inputSchema": { "type": "object", "properties": {
              "solver": { "type": "string", "enum": ["frame", "frame-pinned", "frame-pdelta", "frame-pinned-pdelta", "simple"] },
              "slabs": { "type": "string", "enum": ["grillage", "shell"], "description": "How slabs are analysed: a grillage of strips (default) or shell elements, whose design moments include the twisting moment. Kept for the next analyses and design checks." } } },
          "annotations": ro },
        { "name": "run_buckling", "title": "Run linear buckling",
          "description": "Linear buckling of the 3D frame: for each ultimate combination, the lowest factors by which its loads would have to grow to reach the elastic critical load, and where the structure buckles (joint_share near 1: sway of the structure; near 0: a member between its joints). Does not change the model. Assumptions to report: flexural buckling only (no lateral-torsional, torsional or local buckling), elastic, gross stiffness (concrete cracking lowers the factors), and bracing that is not in the 3D model does not hold the members.",
          "inputSchema": { "type": "object", "properties": {
              "modes": { "type": "integer", "minimum": 1, "maximum": 50, "default": 3, "description": "Modes per combination" } } },
          "annotations": ro },
        { "name": "run_design_checks", "title": "Run design checks",
          "description": "Code checks with clause references, utilization ratios and the simplifying assumptions used.",
          "inputSchema": { "type": "object", "required": ["code"], "properties": {
              "code": { "type": "string", "enum": codes },
              "only_failing": { "type": "boolean" } } },
          "annotations": ro },
        { "name": "design_reinforcement", "title": "Design reinforcement (proposal)",
          "description": "Designs the bars of every concrete beam, column, wall, slab, footing, strip footing and pile cap with a concrete code: the lightest arrangement that passes the code's own checks. Returns a proposal (dry-run) to commit with commit_proposal, the designed arrangements and anything that could not be made to pass.",
          "inputSchema": { "type": "object", "required": ["code"], "properties": {
              "code": { "type": "string", "enum": codes } } } },
        { "name": "material_list", "title": "Material list",
          "description": "Quantity takeoff of the model: steel members by grade and profile (length, mass), concrete volume by class and element type, formwork area by element type (m², m² per m³, with the measuring rule), reinforcement by diameter (cut lengths with anchorages, hooks and laps) and welded mesh, connection plates and bolts. No waste.",
          "inputSchema": { "type": "object", "properties": {} },
          "annotations": ro },
        { "name": "section_properties", "title": "Properties of a section",
          "description": "Properties of a section of any outline, with holes: area, second moments and principal axes, elastic and plastic moduli and, by finite elements, the torsion constant J, the shear centre (from the centroid) and the warping constant Cw. Results in SI (m). One homogeneous material, elastic, gross section. Does not read or change the model.",
          "inputSchema": { "type": "object", "required": ["outline"], "properties": {
              "outline": { "type": "array", "minItems": 3, "items": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 }, "description": "Points [x, y] in metres" },
              "holes": { "type": "array", "items": { "type": "array", "minItems": 3, "items": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 } }, "description": "The points of each hole" } } },
          "annotations": ro },
        { "name": "find_clashes", "title": "Clashes within the structure",
          "description": "Pairs of elements whose solids share space when they should not: a brace through a beam, a member drawn twice, footings on top of each other. Each with its marks, volume in common (m³), mean depth and position (m) and level. Members that meet, slabs over their beams, members of a joint and parts of one component are not clashes. Roofs, plate elements and connections against each other are not looked at.",
          "inputSchema": { "type": "object", "properties": {
              "tolerance": { "type": "number", "minimum": 0, "description": "Overlaps no deeper than this are contacts (m, default 0.001)" } } },
          "annotations": ro },
        { "name": "bar_schedule", "title": "Bending schedule",
          "description": "The bending schedule of the concrete elements (RFC 0011): one mark per identical bar of the project (or per element), with its ISO 3766 shape code, dimensions A, B… (m), diameter, grade, count, cut length, mass and the elements it goes in; the steel by grade and diameter with the stock bars to buy; and the anchorages and laps the bars cannot make. Use it to answer how much steel there is or which bars cannot anchor.",
          "inputSchema": { "type": "object", "properties": {
              "element": { "type": "string", "description": "Only this element's marks: mark, UUID or prefix" },
              "per_element": { "type": "boolean", "description": "Marks restart in each element" },
              "waste": { "type": "number", "description": "Waste allowance on the summary's mass, as a fraction (0.05 = 5 %)" } } },
          "annotations": ro },
        { "name": "explain_check", "title": "Explain checks of an element",
          "description": "Calculation record of an element's checks: inputs, formulas with the code's symbols, intermediate values, resistance, ratio, clause and assumptions. Use it to justify a result to the user or to understand why a member fails.",
          "inputSchema": { "type": "object", "required": ["element"], "properties": {
              "element": { "type": "string", "description": "Mark (e.g. 'B101'), UUID or UUID prefix" },
              "code": { "type": "string", "enum": codes } } },
          "annotations": ro }
    ])
}

fn resource_defs(s: &Session) -> Value {
    let mut v = vec![
        json!({ "uri": "structurecraft://model/summary", "name": "model-summary", "mimeType": "application/json" }),
        json!({ "uri": "structurecraft://model/elements", "name": "model-elements", "mimeType": "application/json" }),
        json!({ "uri": "structurecraft://model/loads", "name": "model-loads", "description": "Loads of every family with id, case, target and description", "mimeType": "application/json" }),
        json!({ "uri": "structurecraft://proposals", "name": "pending-proposals", "mimeType": "application/json" }),
        json!({ "uri": "structurecraft://audit/journal", "name": "audit-journal", "description": "Last 100 transactions with author, origin, intent", "mimeType": "application/json" }),
        json!({ "uri": "structurecraft://catalog", "name": "catalog", "mimeType": "application/json" }),
        json!({ "uri": "structurecraft://results/analysis", "name": "analysis-results", "mimeType": "application/json" }),
    ];
    for c in s.codes().ids() {
        v.push(json!({ "uri": format!("structurecraft://results/checks/{c}"), "name": format!("checks-{c}"), "mimeType": "application/json" }));
    }
    json!(v)
}

fn prompt_defs() -> Value {
    json!([
        { "name": "review_structure", "title": "Structural review",
          "description": "Guided review: consistency, analysis, code checks, and a prioritized list of findings.",
          "arguments": [ { "name": "code", "description": "nbr8800 | nbr6118", "required": true } ] },
        { "name": "size_members", "title": "Size failing members",
          "description": "Find failing members and PROPOSE (not commit) the lightest section that passes.",
          "arguments": [ { "name": "code", "required": true }, { "name": "target_ratio", "description": "max utilization, default 0.9" } ] },
        { "name": "audit_agent_changes", "title": "Audit AI changes",
          "description": "Summarize changes made or proposed by agents, from the audit journal." }
    ])
}

fn get_prompt(params: &Value, fmt: &Formatter) -> Result<Value, (i64, String)> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or(json!({}));
    let a = |k: &str, d: &str| args.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
    let lang = fmt.locale.tag();
    let text = match name {
        "review_structure" => format!(
            "Review the structural model using design code {code}. Steps: (1) get_model_summary and validate_model; \
             (2) run_analysis and note solver warnings; (3) run_design_checks code={code}; \
             (4) report a table of failing or near-limit members (ratio > 0.9) with clause references, \
             (5) list every simplifying assumption reported by the checks. Do not modify the model. Answer in {lang}.",
            code = a("code", "nbr8800")
        ),
        "size_members" => format!(
            "Using design code {code}, find members with utilization above {r}. Use list_catalog to choose the lightest \
             adequate section, then call propose_changes with set_section commands (one proposal, clear intent). \
             Re-check is only valid after a human applies the proposal; do not call commit_proposal unless the user \
             explicitly asks and the server allows it. Show the diff and token. Answer in {lang}.",
            code = a("code", "nbr8800"),
            r = a("target_ratio", "0.9")
        ),
        "audit_agent_changes" => format!(
            "Read structurecraft://audit/journal and structurecraft://proposals. Summarize what agents changed or proposed, \
             who approved each change, and anything that still needs human review. Answer in {lang}."
        ),
        _ => return Err((-32602, format!("unknown prompt: {name}"))),
    };
    Ok(json!({ "messages": [{ "role": "user", "content": { "type": "text", "text": text } }] }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_api::i18n::{Locale, UnitSystem};

    fn server() -> McpServer {
        McpServer::new(
            Session::new("demo", "en-US"),
            Formatter::new(Locale::EnUs, UnitSystem::SiKn),
        )
    }

    fn call(s: &mut McpServer, method: &str, params: Value) -> Value {
        s.handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }))
            .unwrap()
    }

    /// A subscribed client is told when another process changes the project file.
    #[test]
    fn subscriptions_report_external_changes() {
        let dir = std::env::temp_dir().join(format!("stcad-mcp-sub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.stcad");
        let mut s0 = Session::new("p", "en-US");
        s0.save_as(&path, true).unwrap();
        let mut s = McpServer::new(
            Session::open(&path).unwrap(),
            Formatter::new(Locale::EnUs, UnitSystem::SiKn),
        );
        let r = call(
            &mut s,
            "resources/subscribe",
            json!({ "uri": "structurecraft://model/summary" }),
        );
        assert!(r.get("result").is_some(), "{r}");
        assert!(s.pending_notifications().is_empty());
        // another process (the CLI, the app) edits and saves
        std::thread::sleep(std::time::Duration::from_millis(20));
        let mut other = Session::open(&path).unwrap();
        let ctx = ExecContext::local_human(Origin::Cli, "add level");
        other
            .execute(
                &[app_api::Command::CreateLevel {
                    name: "L1".into(),
                    elevation: 3.0,
                }],
                &ctx,
            )
            .unwrap();
        other.save().unwrap();
        let n = s.pending_notifications();
        assert_eq!(n.len(), 1, "{n:?}");
        assert_eq!(n[0]["method"], "notifications/resources/updated");
        assert_eq!(n[0]["params"]["uri"], "structurecraft://model/summary");
        assert!(s.pending_notifications().is_empty(), "reported once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn handshake_and_governed_mutation() {
        let mut s = server();
        let init = call(
            &mut s,
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "clientInfo": { "name": "test-agent", "version": "1" } }),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert!(
            s.handle(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
                .is_none()
        );

        let tools = call(&mut s, "tools/list", json!({}));
        assert!(tools["result"]["tools"].as_array().unwrap().len() >= 8);

        let p = call(
            &mut s,
            "tools/call",
            json!({ "name": "propose_changes", "arguments": {
            "intent": "add beam",
            "commands": [{ "op": "create_member", "kind": "beam", "start": [0,0,3], "end": [6,0,3],
                           "material": "A572-50", "section": { "type": "catalog", "designation": "W250x25.3" }, "name": "B1" }] } }),
        );
        let token = p["result"]["structuredContent"]["token"]
            .as_str()
            .unwrap()
            .to_string();

        // default mode = propose: a commit by the agent is refused as a tool error
        let c = call(
            &mut s,
            "tools/call",
            json!({ "name": "commit_proposal", "arguments": { "token": token } }),
        );
        assert_eq!(c["result"]["isError"], true);
        assert!(s.session.model().elements.is_empty());

        let unknown = call(
            &mut s,
            "tools/call",
            json!({ "name": "nope", "arguments": {} }),
        );
        assert_eq!(unknown["error"]["code"], -32602);
    }

    /// Agents find loads (to delete them) with `list_loads` and the loads resource.
    #[test]
    fn loads_are_listed_for_agents() {
        let mut s = server();
        let ctx = ExecContext::local_human(Origin::Cli, "frame");
        let cmds: Vec<Command> = serde_json::from_value(json!([
            { "op": "create_member", "kind": "beam", "start": [0,0,3], "end": [6,0,3],
              "material": "A572-50", "section": { "type": "catalog", "designation": "W250x25.3" }, "name": "B1" },
            { "op": "add_member_load", "element": "B1", "case": "Q", "kind": "point", "q": 20000, "a": 2.5 },
            { "op": "add_member_load", "element": "B1", "case": "G", "q": 5000 },
            { "op": "add_nodal_load", "position": [6,0,3], "case": "Q", "force": [1000, 0, 0] },
            { "op": "add_member_load", "element": "B1", "case": "G", "kind": "temperature", "dt": 15, "dt_y": -10 },
            { "op": "add_imposed_displacement", "position": [6,0,0], "case": "G", "translation": [0, 0, -0.01] },
            { "op": "create_wall", "start": [10, 0], "end": [14, 0], "base": 0, "top": 3,
              "thickness": 0.2, "material": "C30", "name": "PAR1" },
            { "op": "add_panel_load", "element": "PAR1", "case": "G", "kind": "hydrostatic",
              "gamma": 10000, "z0": 3 }
        ]))
        .unwrap();
        s.session.execute(&cmds, &ctx).unwrap();
        let r = call(
            &mut s,
            "tools/call",
            json!({ "name": "list_loads", "arguments": { "case": "G" } }),
        );
        let items = r["result"]["structuredContent"]["items"]
            .as_array()
            .unwrap();
        assert!(
            items
                .iter()
                .any(|i| i["family"] == "imposed_displacement"
                    && i["record"]["translation"][2] == -0.01),
            "{r}"
        );
        assert!(
            items.iter().any(|i| i["record"]["kind"] == "temperature"
                && i["text"].as_str().unwrap().contains("15.0 K")),
            "{r}"
        );
        assert!(
            items.iter().any(|i| i["family"] == "panel"
                && i["target"] == "PAR1"
                && i["record"]["gamma"] == 10000.0
                && i["text"].as_str().unwrap().contains("10.00 kN/m³")),
            "{r}"
        );
        let r = call(
            &mut s,
            "tools/call",
            json!({ "name": "list_loads", "arguments": { "element": "B1", "case": "Q" } }),
        );
        let items = r["result"]["structuredContent"]["items"]
            .as_array()
            .unwrap();
        assert_eq!(items.len(), 1, "{r}");
        assert_eq!(items[0]["family"], "member");
        assert_eq!(items[0]["record"]["kind"], "point");
        assert_eq!(items[0]["record"]["a"], 2.5);
        assert!(
            items[0]["text"]
                .as_str()
                .unwrap()
                .contains("point 20.00 kN at 2.500 m"),
            "{}",
            items[0]["text"]
        );
        let all = call(
            &mut s,
            "resources/read",
            json!({ "uri": "structurecraft://model/loads" }),
        );
        let text = all["result"]["contents"][0]["text"].as_str().unwrap();
        let v: Value = serde_json::from_str(text).unwrap();
        assert_eq!(v.as_array().unwrap().len(), 6);
        let tools = call(&mut s, "tools/list", json!({}));
        assert!(
            tools["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["name"] == "list_loads" && t["annotations"]["readOnlyHint"] == true)
        );
    }

    /// Load case categories and combination settings (RFC 0007) go through propose_changes and
    /// show in the model summary.
    /// What agents read of the drawings: values measured now, and what is loose.
    #[test]
    fn annotations_are_listed_for_agents() {
        let mut s = server();
        let cmds: Vec<Command> = serde_json::from_value(json!([
            {"op": "create_level", "name": "L1", "elevation": 3},
            {"op": "create_grid_line", "name": "1", "direction": "x", "offset": 0},
            {"op": "create_grid_line", "name": "2", "direction": "x", "offset": 6},
            {"op": "create_dimension", "view": {"plan": "L1"},
                "a": {"on": "grid", "grid": "1", "at": [0, 0]},
                "b": {"on": "grid", "grid": "2", "at": [6, 0]}, "offset": 1},
            {"op": "create_text", "view": {"elevation": "1"}, "at": [0, 0], "text": "note"},
            {"op": "delete_grid_line", "grid": "2"},
        ]))
        .unwrap();
        s.session
            .execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let list = |s: &mut McpServer, args: Value| {
            call(
                s,
                "tools/call",
                json!({ "name": "list_annotations", "arguments": args }),
            )
        };
        let r = list(&mut s, json!({}));
        let items = &r["result"]["structuredContent"]["items"];
        assert_eq!(items.as_array().unwrap().len(), 2, "{r}");
        let r = list(&mut s, json!({ "view": { "plan": "L1" } }));
        let items = &r["result"]["structuredContent"]["items"];
        assert_eq!(items.as_array().unwrap().len(), 1, "{r}");
        assert_eq!(items[0]["text"], "6.000 m");
        assert_eq!(items[0]["value"], 6.0);
        assert_eq!(items[0]["state"], "loose");
        assert_eq!(items[0]["view"], json!({ "plan": "L1" }));
        let r = list(&mut s, json!({ "view": { "plan": "nope" } }));
        assert!(r.to_string().contains("no level matches"), "{r}");
    }

    #[test]
    fn sheets_are_proposed_and_listed() {
        let mut s = server();
        let cmds: Vec<Command> = serde_json::from_value(json!([
            {"op": "create_sheet", "number": "S-1", "title": "Index", "format": "A3"},
            {"op": "place_on_sheet", "sheet": "S-1", "content": {"table": "sheet_index"}, "at": [30, 150]},
        ]))
        .unwrap();
        s.session
            .execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let r = call(
            &mut s,
            "tools/call",
            json!({ "name": "list_sheets", "arguments": {} }),
        );
        let items = &r["result"]["structuredContent"]["items"];
        assert_eq!(items.as_array().unwrap().len(), 1, "{r}");
        assert_eq!(items[0]["number"], "S-1");
        assert_eq!(items[0]["items"].as_array().unwrap().len(), 1, "{r}");
    }

    #[test]
    fn load_categories_and_combination_settings() {
        let mut s = server();
        let p = call(
            &mut s,
            "tools/call",
            json!({ "name": "propose_changes", "arguments": {
            "intent": "categories",
            "commands": [
                { "op": "create_load_case", "id": "G1", "nature": "permanent", "category": "self_weight_cast" },
                { "op": "update_load_case", "id": "Q", "category": "residential", "psi2": 0.25 },
                { "op": "set_combination_settings", "nbr8681": { "approach": "grouped" } }] } }),
        );
        assert_eq!(p["result"]["isError"], false, "{p}");
        let diff = p["result"]["structuredContent"]["diff"].to_string();
        assert!(diff.contains("load case G1 (self_weight_cast)"), "{diff}");
        assert!(
            diff.contains("combination settings (NBR 8681: grouped"),
            "{diff}"
        );
        // a proposal changes nothing; apply it as the human would
        let cmds: Vec<Command> = serde_json::from_value(json!([
            { "op": "update_load_case", "id": "Q", "category": "residential", "psi2": 0.25 },
            { "op": "set_combination_settings", "nbr8681": { "approach": "grouped" } }
        ]))
        .unwrap();
        s.session
            .execute(&cmds, &ExecContext::local_human(Origin::Gui, "apply"))
            .unwrap();
        let sum = call(
            &mut s,
            "tools/call",
            json!({ "name": "get_model_summary", "arguments": {} }),
        );
        let sc = &sum["result"]["structuredContent"];
        assert_eq!(sc["combination_settings"]["nbr8681"]["approach"], "grouped");
        let q = sc["load_case_details"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == "Q")
            .unwrap();
        assert_eq!(q["category"], "residential");
        assert_eq!(q["psi2"], 0.25);
        // a category that does not fit the nature is a tool error the agent can fix
        let bad = call(
            &mut s,
            "tools/call",
            json!({ "name": "propose_changes", "arguments": {
            "intent": "bad", "commands": [
                { "op": "create_load_case", "id": "W2", "nature": "wind", "category": "storage" }] } }),
        );
        assert_eq!(bad["result"]["isError"], true, "{bad}");
        // the schema offers the new commands
        let tools = call(&mut s, "tools/list", json!({})).to_string();
        for op in [
            "update_load_case",
            "set_combination_settings",
            "self_weight_cast",
        ] {
            assert!(tools.contains(op), "{op}");
        }
    }

    /// RFC 0011 §11: an agent reads the bending schedule, the steel by diameter and the bars
    /// that cannot anchor.
    #[test]
    fn bar_schedule_for_agents() {
        let mut s = server();
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/slab-floor.json")).unwrap();
        s.session
            .execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let r = call(
            &mut s,
            "tools/call",
            json!({ "name": "bar_schedule", "arguments": { "waste": 0.05 } }),
        );
        let sc = &r["result"]["structuredContent"];
        let marks = sc["marks"].as_array().unwrap();
        assert!(!marks.is_empty());
        assert_eq!(marks[0]["mark"], "N1");
        assert!(marks.iter().any(|m| m["shape_code"] == "51"));
        assert!(!sc["summary"].as_array().unwrap().is_empty());
        let one = call(
            &mut s,
            "tools/call",
            json!({ "name": "bar_schedule", "arguments": { "element": "B1" } }),
        );
        let rows = one["result"]["structuredContent"]["marks"]
            .as_array()
            .unwrap();
        assert!(rows.iter().all(|m| m["elements"][0][0] == "B1"));
        let sum = call(
            &mut s,
            "tools/call",
            json!({ "name": "get_model_summary", "arguments": {} }),
        );
        let steel = sum["result"]["structuredContent"]["steel_by_diameter"]
            .as_object()
            .unwrap();
        assert!(steel.keys().any(|k| k.starts_with("CA-50")), "{steel:?}");
    }

    /// Agents read the formwork areas.
    #[test]
    fn formwork_for_agents() {
        let mut s = server();
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/slab-floor.json")).unwrap();
        s.session
            .execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let r = call(
            &mut s,
            "tools/call",
            json!({ "name": "material_list", "arguments": {} }),
        );
        let areas = &r["result"]["structuredContent"]["formwork"];
        assert!(areas["total"].as_f64().unwrap() > 60.0, "{areas}");
    }

    /// Agents read the clashes with their marks.
    /// Buckling answers with the load factors and without the shapes, and refuses a bad count.
    #[test]
    fn buckling_over_mcp() {
        let mut s = server();
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        s.session
            .execute(&cmds, &ExecContext::local_human(Origin::Gui, "frame"))
            .unwrap();
        let mut run = |args: Value| {
            call(
                &mut s,
                "tools/call",
                json!({ "name": "run_buckling", "arguments": args }),
            )
        };
        let r = run(json!({ "modes": 2 }));
        let c = &r["result"]["structuredContent"]["combinations"][0];
        assert_eq!(c["modes"].as_array().unwrap().len(), 2, "{r}");
        assert!(c["modes"][0]["factor"].as_f64().unwrap() > 0.0);
        assert!(c["modes"][0]["shape"].as_array().unwrap().is_empty());
        assert_eq!(run(json!({ "modes": 0 }))["error"]["code"], -32602);
    }

    /// RFC 0023, phase 3: a 100 × 10 mm flat, by its points.
    #[test]
    fn section_properties_for_agents() {
        let mut s = server();
        let mut run = |args: Value| {
            call(
                &mut s,
                "tools/call",
                json!({ "name": "section_properties", "arguments": args }),
            )
        };
        let r = run(json!({ "outline": [[0, 0], [0.1, 0], [0.1, 0.01], [0, 0.01]] }));
        let p = &r["result"]["structuredContent"]["outline"];
        assert!((p["area"].as_f64().unwrap() - 1e-3).abs() < 1e-12, "{r}");
        assert_eq!(run(json!({}))["error"]["code"], -32602);
    }

    #[test]
    fn clashes_for_agents() {
        let mut s = server();
        let mut cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/slab-floor.json")).unwrap();
        // a brace through the middle of B1
        cmds.push(
            serde_json::from_value(json!({
                "op": "create_member", "kind": "brace", "start": [2.5, -1, 2.95],
                "end": [2.5, 1, 2.95], "material": "C30",
                "section": { "type": "rectangular", "b": 0.1, "h": 0.1 }, "name": "D1"
            }))
            .unwrap(),
        );
        s.session
            .execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let r = call(
            &mut s,
            "tools/call",
            json!({ "name": "find_clashes", "arguments": {} }),
        );
        let r = &r["result"]["structuredContent"];
        let clash = r["clashes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["labels"] == json!(["B1", "D1"]));
        assert!(clash.is_some(), "{r}");
    }
}
