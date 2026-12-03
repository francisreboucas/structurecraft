//! Plugin components, generators and exporters (RFC 0009, phases 2-3) with the example package
//! `examples/plugins/demo-truss` (Python). Skipped where Python is missing.
//!
//! This binary sets the process's plugin registry, so every test starts with [`setup`].

use std::path::Path;

use app_api::components::{self, ComponentSpec};
use app_api::core_bim::Origin;
use app_api::plugins::{self, Registry};
use app_api::{Command, ExecContext, Session};

fn python() -> bool {
    ["python", "python3"].iter().any(|p| {
        std::process::Command::new(p)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

/// The example packages as this process's plugins; false (test skipped) without Python.
fn setup() -> bool {
    if !python() {
        eprintln!("python not found: plugin test skipped");
        return false;
    }
    let ex = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins");
    let _ = plugins::init_registry(Registry::load(
        None,
        &[ex.join("demo-truss"), ex.join("demo-asd")],
    ));
    assert!(plugins::registry().active_package("demo-truss").is_some());
    true
}

fn ctx() -> ExecContext {
    ExecContext::local_human(Origin::Cli, "plugin test")
}

fn warren(depth: f64, panels: i64) -> ComponentSpec {
    serde_json::from_value(serde_json::json!({
        "component": "plugin", "plugin": "demo-truss", "id": "warren",
        "points": [[0, 0, 4], [12, 0, 4]],
        "params": {"depth": depth, "panels": panels},
    }))
    .unwrap()
}

fn top_z(s: &Session, name: &str) -> f64 {
    let e = s
        .model()
        .elements
        .values()
        .find(|e| e.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no {name}"));
    e.axis().expect("a member").start.z
}

/// A plugin component is built, tagged, rebuilt with a new depth and deleted as one, and its
/// item is in the panel's catalog.
#[test]
fn a_plugin_component_is_built_edited_and_deleted() {
    if !setup() {
        return;
    }
    let item = components::plugin_item("demo-truss", "warren").expect("the plugin's item");
    assert!(item.number >= 9000 && item.plugin.is_some());
    assert_eq!(item.plugin_text("pt-BR").unwrap().0, "Treliça Warren");
    let spec = ComponentSpec::for_item(item.id, &[], &[[0.0; 3], [6.0, 0.0, 0.0]], {
        app_api::workspace::workspace("br-abnt")
    })
    .unwrap();
    assert!(
        matches!(&spec, ComponentSpec::Plugin { params, .. } if params["panels"] == 6),
        "{spec:?}"
    );

    let mut s = Session::new("t", "en-US");
    s.execute(
        &[Command::CreateComponent {
            spec: warren(1.2, 6),
            name: None,
        }],
        &ctx(),
    )
    .unwrap();
    // 6 bottom and 6 top chords, 6 diagonals, 2 verticals, named after the prefix TRW
    let parts = components::parts(s.model(), "TRW1");
    assert_eq!(parts.len(), 20);
    assert!((top_z(&s, "TRW1-TC1") - 5.2).abs() < 1e-9);

    // editing: delete and create again with another depth, in one transaction
    s.execute(
        &[
            Command::DeleteComponent {
                component: "TRW1".into(),
            },
            Command::CreateComponent {
                spec: warren(2.0, 4),
                name: Some("TRW1".into()),
            },
        ],
        &ctx(),
    )
    .unwrap();
    assert_eq!(components::parts(s.model(), "TRW1").len(), 14);
    assert!((top_z(&s, "TRW1-TC1") - 6.0).abs() < 1e-9);

    s.execute(
        &[Command::DeleteComponent {
            component: "TRW1".into(),
        }],
        &ctx(),
    )
    .unwrap();
    assert!(s.model().elements.is_empty());
}

/// Parameters are checked against the manifest before the plugin is asked; an unknown plugin
/// or component says so.
#[test]
fn bad_requests_are_refused_with_the_reason() {
    if !setup() {
        return;
    }
    let mut s = Session::new("t", "en-US");
    let err = |spec: serde_json::Value| -> String {
        let spec: ComponentSpec = serde_json::from_value(spec).unwrap();
        let mut s2 = Session::new("t", "en-US");
        s2.execute(&[Command::CreateComponent { spec, name: None }], &ctx())
            .unwrap_err()
            .to_string()
    };
    let base = serde_json::json!({"component": "plugin", "plugin": "demo-truss", "id": "warren",
        "points": [[0, 0, 0], [6, 0, 0]]});
    let mut v = base.clone();
    v["params"] = serde_json::json!({"depth": 0.05});
    assert!(err(v).contains("below the minimum"));
    let mut v = base.clone();
    v["params"] = serde_json::json!({"spin": 1});
    assert!(err(v).contains("unknown parameter 'spin'"));
    let mut v = base.clone();
    v["plugin"] = "nope".into();
    assert!(err(v).contains("not installed"));
    let mut v = base.clone();
    v["id"] = "pratt".into();
    assert!(err(v).contains("no component 'pratt'"));
    // the plugin's own error comes back with its name
    let mut v = base;
    v["points"] = serde_json::json!([]);
    let e = err(v);
    assert!(e.contains("demo-truss") && e.contains("two ends"), "{e}");
    assert!(s.model().elements.is_empty());
    s.execute(&[], &ctx()).ok();
}

/// A generator's members are one transaction: one undo removes them all; running it again
/// picks a free prefix; a preview commits without asking the plugin again.
#[test]
fn a_generator_is_one_undoable_transaction() {
    if !setup() {
        return;
    }
    let gen_cmd = |bays: i64| -> Command {
        serde_json::from_value(serde_json::json!({
            "op": "generate", "plugin": "demo-truss", "generator": "portal",
            "params": {"bays": bays, "span": 10}
        }))
        .unwrap()
    };
    let mut s = Session::new("t", "en-US");
    s.execute(&[gen_cmd(2)], &ctx()).unwrap();
    // 3 frames of 2 columns and a beam, and 2 ties on each side between them
    assert_eq!(s.model().elements.len(), 13);
    let names: Vec<String> = s
        .model()
        .elements
        .values()
        .filter_map(|e| e.name.clone())
        .collect();
    assert!(names.iter().all(|n| n.starts_with("PRT1-")), "{names:?}");
    s.execute(&[gen_cmd(1)], &ctx()).unwrap();
    // one more frame and its two ties
    assert_eq!(s.model().elements.len(), 13 + 8);
    assert!(
        s.model()
            .elements
            .values()
            .any(|e| e.name.as_deref() == Some("PRT2-B1"))
    );
    s.undo(&ctx()).unwrap();
    assert_eq!(s.model().elements.len(), 13);
    // the analysis runs on what it made
    assert!(!s.analyze().members.is_empty());

    let p = s.preview(&[gen_cmd(1)], &ctx()).unwrap();
    s.commit_proposal(&p.token, &ctx()).unwrap();
    assert_eq!(s.model().elements.len(), 13 + 8);
}

#[test]
fn an_exporter_gets_the_checks_it_needs() {
    if !setup() {
        return;
    }
    let reg = plugins::registry();
    let (p, e) = reg.exporter_for("CSV").expect("demo-truss writes .csv");
    assert_eq!((p.id.as_str(), e.id.as_str()), ("demo-truss", "csv"));
    assert!(reg.exporter_for("xyz").is_none());

    let mut s = Session::new("export", "en-US");
    let portal: Command = serde_json::from_value(serde_json::json!({
        "op": "generate", "plugin": "demo-truss", "generator": "portal",
        "params": {"bays": 1},
    }))
    .unwrap();
    s.execute(&[portal], &ctx()).unwrap();
    let csv =
        String::from_utf8(plugins::requests::export(&mut s, "demo-truss", "csv", "csv").unwrap())
            .unwrap();
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines[0], "mark,kind,section,material,length_m,utilization");
    // the 8 members of one bay, each with the utilization of its checks
    assert_eq!(lines.len(), 9, "{csv}");
    let col = lines.iter().find(|l| l.starts_with("PRT1-C0A,")).unwrap();
    let u: f64 = col.rsplit(',').next().unwrap().parse().unwrap();
    assert!(u > 0.0 && u < 1.0, "{col}");

    let err = plugins::requests::export(&mut s, "demo-truss", "nope", "csv").unwrap_err();
    assert!(err.contains("no exporter 'nope'"), "{err}");
}
