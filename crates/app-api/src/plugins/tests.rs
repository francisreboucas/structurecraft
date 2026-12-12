use std::path::Path;
use std::time::Duration;

use super::*;
use crate::{Command, ExecContext, Session};
use analysis_engine::PropertyResolver;
use core_bim::Origin;

fn has_python() -> bool {
    ["python", "python3"].iter().any(|p| {
        std::process::Command::new(p)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/plugins")
        .join(name)
}

/// A fresh temporary folder under the target directory.
fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "stcad-plugins-{name}-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

const CATALOG: &str = r#"format = 2
name = "Plugin shapes"
source = "test"
status = "illustrative"
[[shape]]
designation = "PLG100"
d = 100.0
bf = 50.0
tw = 5.0
tf = 8.0
"#;

/// The example plugin (Python) checks the example frame's steel beam. Skipped without Python.
#[test]
fn example_plugin_checks_a_beam() {
    if !has_python() {
        eprintln!("python not found: plugin test skipped");
        return;
    }
    let r = Registry::load(None, &[example("demo-asd")]);
    checks_a_beam(&r);
}

/// The same package served by the embedded interpreter: only the manifest changes
/// (`script = "asd.py"` for `command`), and no Python needs to be installed.
#[test]
fn a_script_package_checks_a_beam() {
    let d = temp("script-pkg");
    let manifest = std::fs::read_to_string(example("demo-asd").join("plugin.toml")).unwrap();
    write(
        &d.join("plugin.toml"),
        &manifest.replace("command = [\"python\", \"asd.py\"]", "script = \"asd.py\""),
    );
    std::fs::copy(example("demo-asd").join("asd.py"), d.join("asd.py")).unwrap();
    let r = Registry::load(None, std::slice::from_ref(&d));
    assert!(r.packages[0].manifest.as_ref().unwrap().script.is_some());
    checks_a_beam(&r);
    // a script that does not load is a process error with its traceback
    write(&d.join("asd.py"), "import nope\n");
    let r = Registry::load(None, std::slice::from_ref(&d));
    let e = r.packages[0]
        .process()
        .unwrap()
        .request(serde_json::json!({"method": "hello"}))
        .unwrap_err();
    assert!(
        matches!(&e, PluginError::Process(m) if m.contains("nope")),
        "{e:?}"
    );
}

fn checks_a_beam(r: &Registry) {
    assert!(r.packages[0].active(), "{:?}", r.packages[0].error);
    let code = &r.codes()[0];
    assert_eq!(code.id(), "demo-asd:2024");
    let mut s = Session::new("t", "en-US");
    let cmds: Vec<Command> =
        serde_json::from_str(include_str!("../../../../examples/mixed-frame.json")).unwrap();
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
        building: None,
        params: &design_codes::Params::DEFAULTS,
    };
    let checks = code.check_member(&ctx);
    assert_eq!(checks.len(), 2, "{checks:?}");
    assert!(
        checks
            .iter()
            .all(|c| c.code == "demo-asd:2024" && !c.steps.is_empty())
    );
}

/// Format-1 manifests in a `STCAD_PLUGINS` folder still load, as one-code packages.
#[test]
fn format_1_manifests_still_load() {
    let d = temp("v1");
    write(
        &d.join("old-code.toml"),
        "format = 1\nid = \"old:1\"\nfamily = \"steel\"\nworkspaces = [\"us\"]\ncommand = [\"x\"]\n",
    );
    let r = Registry::load(None, std::slice::from_ref(&d));
    assert_eq!(r.packages.len(), 1);
    assert_eq!(r.packages[0].id, "old-code");
    assert!(r.packages[0].active());
    assert_eq!(r.codes()[0].id(), "old:1");
    // `workspaces` is retired (RFC 0014): read, and ignored
    assert_eq!(
        r.packages[0].manifest.as_ref().unwrap().codes[0].workspaces,
        ["us"]
    );
}

/// A package ships environment folders and adds libraries to environments (RFC 0014,
/// phase 7): the registry hands both over with each library's text.
#[test]
fn packages_bring_environments_and_extensions() {
    let d = temp("envs");
    write(
        &d.join(MANIFEST),
        "format = 2\nid = \"acme\"\nenvironments = [\"environments\"]\n\n[[extends]]\nenvironment = \"usa\"\nlibraries = [\"catalogs\"]\n",
    );
    write(
        &d.join("environments/acme-us/environment.toml"),
        "format = 1\n",
    );
    write(
        &d.join("environments/notes/readme.txt"),
        "not an environment",
    );
    write(&d.join("catalogs/a.toml"), CATALOG);
    let r = Registry::load(None, std::slice::from_ref(&d));
    assert!(r.packages[0].active(), "{:?}", r.packages[0].error);
    let p = r.environment_plugins();
    assert_eq!(p.environments.len(), 1);
    assert!(p.environments[0].1.ends_with("acme-us"));
    assert_eq!(p.extensions.len(), 1);
    assert_eq!(p.extensions[0].environment, "usa");
    assert_eq!(p.extensions[0].libraries[0].1, CATALOG);
    // an [[extends]] without libraries, or with a path out of the package, is refused
    for bad in [
        "format = 2\nid = \"b\"\n[[extends]]\nenvironment = \"usa\"\nlibraries = []\n",
        "format = 2\nid = \"b\"\n[[extends]]\nenvironment = \"usa\"\nlibraries = [\"../x.toml\"]\n",
    ] {
        assert!(Manifest::parse(bad, "b").is_err(), "{bad}");
    }
}

/// Install, list, disable, enable and remove in a temporary home; a broken package, a
/// duplicate id and a code that shadows a built-in one are listed with their error.
#[test]
fn packages_are_installed_switched_and_removed() {
    let home = temp("home");
    let src = temp("src");
    write(
        &src.join(MANIFEST),
        "format = 2\nid = \"shapes\"\nversion = \"1.0.0\"\nname = \"Shapes\"\ncatalogs = [\"catalogs\"]\n",
    );
    write(&src.join("catalogs/a.toml"), CATALOG);
    write(&src.join(".git/HEAD"), "ref");

    let m = install(&home, &src, false).unwrap();
    assert_eq!(m.id, "shapes");
    let dest = plugins_dir(&home).join("shapes");
    assert!(dest.join("catalogs/a.toml").is_file());
    assert!(
        !dest.join(".git").exists(),
        "version control folders are not copied"
    );
    let again = install(&home, &src, false).unwrap_err();
    assert!(again.contains("already installed"), "{again}");
    install(&home, &src, true).unwrap();

    let r = Registry::load(Some(&home), &[]);
    let p = r.package("shapes").unwrap();
    assert!(p.active() && p.source == Source::Installed);
    assert_eq!(p.catalog_files().len(), 1);
    let json = r.to_json("en-US");
    assert_eq!(json["packages"][0]["status"], "enabled");

    set_enabled(&home, "shapes", false).unwrap();
    let r = Registry::load(Some(&home), &[]);
    assert!(!r.package("shapes").unwrap().active());
    assert!(r.active().next().is_none());
    assert_eq!(r.to_json("en-US")["packages"][0]["status"], "disabled");
    set_enabled(&home, "shapes", true).unwrap();
    assert!(State::read(&home).disabled.is_empty());

    // a broken manifest, a duplicate and a code shadowing NBR 8800
    let env = temp("env");
    write(
        &env.join("broken/plugin.toml"),
        "format = 2\nid = \"Bad Id\"\n",
    );
    write(
        &env.join("dup/plugin.toml"),
        "format = 2\nid = \"shapes\"\ncatalogs = [\"x.toml\"]\n",
    );
    write(
        &env.join("shadow/plugin.toml"),
        "format = 2\nid = \"shadow\"\ncommand = [\"x\"]\n[[code]]\nid = \"nbr8800\"\nfamily = \"steel\"\n",
    );
    let r = Registry::load(Some(&home), std::slice::from_ref(&env));
    let err = |id: &str| r.package(id).unwrap().error.clone().unwrap_or_default();
    assert!(err("broken").contains("lowercase"), "{}", err("broken"));
    assert!(err("shadow").contains("nbr8800"), "{}", err("shadow"));
    // the STCAD_PLUGINS copy comes first, so the installed one is the duplicate
    let dups: Vec<&Package> = r.packages.iter().filter(|p| p.id == "shapes").collect();
    assert_eq!(dups.len(), 2);
    assert!(dups[0].error.is_none());
    assert!(
        dups[1]
            .error
            .as_deref()
            .is_some_and(|e| e.contains("already loaded"))
    );
    assert!(r.codes().is_empty());

    remove(&home, "shapes").unwrap();
    assert!(!dest.exists());
    assert!(remove(&home, "shapes").is_err());
    assert!(remove(&home, "../home").is_err());
}

/// `check` reads a package and its catalogs and starts its process: a process that answers
/// even an error runs; a missing program does not.
#[test]
fn check_reports_catalogs_and_the_process() {
    let d = temp("check");
    write(
        &d.join(MANIFEST),
        "format = 2\nid = \"c\"\ncatalogs = [\"good.toml\", \"bad.toml\"]\ncommand = [\"no-such-program-stcad\"]\n[[generator]]\nid = \"g\"\nname = \"G\"\n",
    );
    write(&d.join("good.toml"), CATALOG);
    write(&d.join("bad.toml"), "format = 9\n");
    let rep = check(&d).unwrap();
    assert!(rep.catalogs[0].1.is_ok());
    assert!(rep.catalogs[1].1.is_err());
    assert!(rep.process.unwrap().is_err());
    if has_python() {
        let rep = check(&example("demo-asd")).unwrap();
        assert_eq!(rep.process, Some(Ok(())));
    }
}

/// A plugin that replies with an error keeps running; one that hangs or answers garbage is
/// stopped, the request fails with its name, and the next request starts it again.
#[test]
fn misbehaving_processes_are_stopped_and_restarted() {
    if !has_python() {
        eprintln!("python not found: plugin test skipped");
        return;
    }
    let d = temp("bad");
    write(
        &d.join("bad.py"),
        r#"import json, sys, time
for line in sys.stdin:
    req = json.loads(line)
    m = req["method"]
    if m == "hang":
        time.sleep(30)
    elif m == "garbage":
        print("not json", flush=True)
    elif m == "fail":
        print(json.dumps({"error": "nope"}), flush=True)
    else:
        print(json.dumps({"ok": req["protocol"]}), flush=True)
"#,
    );
    let p = PluginProcess::new("bad", vec!["python".into(), "bad.py".into()], &d)
        .with_timeout(Duration::from_secs(3));
    let ask = |m: &str| p.request(serde_json::json!({"method": m}));
    assert_eq!(ask("ping").unwrap()["ok"], 2);
    assert_eq!(ask("fail"), Err(PluginError::Reply("bad: nope".into())));
    assert!(p.is_running());
    match ask("garbage") {
        Err(PluginError::Process(e)) => assert!(e.contains("not JSON") && e.starts_with("bad:")),
        other => panic!("{other:?}"),
    }
    assert!(!p.is_running());
    assert_eq!(ask("ping").unwrap()["ok"], 2);
    match ask("hang") {
        Err(PluginError::Process(e)) => assert!(e.contains("no reply within"), "{e}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(ask("ping").unwrap()["ok"], 2);
}
