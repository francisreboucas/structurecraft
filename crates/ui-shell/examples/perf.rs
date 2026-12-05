//! Times what the desktop app does with a project, without a window: what it recomputes when
//! the model changes (an edit, the analysis, the design checks, the solids of the 3D view) and
//! what its panels could ask the session for on every frame.
//!
//! ```text
//! cargo run --release -p ui-shell --example perf -- project.stcad [repeats]
//! ```
//!
//! The project is copied to a temporary folder first: the file given is never written.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use app_api::core_bim::Origin;
use app_api::{Command, ExecContext, Session};

/// The median time of `repeats` runs of `f`.
fn time<T>(repeats: usize, mut f: impl FnMut() -> T) -> Duration {
    let mut all: Vec<Duration> = (0..repeats.max(1))
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(f());
            t.elapsed()
        })
        .collect();
    all.sort();
    all[all.len() / 2]
}

fn row(name: &str, d: Duration) {
    println!("{name:<44} {:>10.3} ms", d.as_secs_f64() * 1e3);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(source) = args.next().map(PathBuf::from) else {
        eprintln!("usage: perf <project.stcad> [repeats]");
        std::process::exit(2);
    };
    let repeats: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(5);

    let dir = std::env::temp_dir().join(format!("stcad-perf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temporary folder");
    let path = dir.join("project.stcad");
    std::fs::copy(&source, &path).expect("copy of the project");
    let journal = app_api::core_bim::document::journal_path(&source);
    if journal.exists() {
        std::fs::copy(&journal, app_api::core_bim::document::journal_path(&path))
            .expect("copy of journal");
    }

    println!("# {}", source.display());
    row(
        "open",
        time(repeats, || Session::open(&path).expect("open")),
    );
    let mut s = Session::open(&path).expect("open");
    {
        let m = s.model();
        println!(
            "# {} elements, {} member loads, {} panel loads, {} transactions, {} bytes",
            m.elements.len(),
            m.member_loads.len(),
            m.panel_loads.len(),
            s.document().journal.len(),
            std::fs::metadata(&path).map(|f| f.len()).unwrap_or(0),
        );
    }

    println!("\n## when the model changes");
    row("save", time(repeats, || s.save().expect("save")));
    row("refresh (file unchanged)", time(repeats, || s.refresh()));
    row(
        "analysis",
        time(repeats, || {
            // another solver and back: the results are dropped and computed again
            s.set_solver(app_api::session::SolverKind::SimpleSpan);
            s.set_solver(app_api::session::SolverKind::Frame);
            s.analyze().members.len()
        }),
    );
    let codes = s.active_codes();
    for code in &codes {
        row(
            &format!("design checks: {code}"),
            time(repeats, || s.check(code).map(|c| c.len()).unwrap_or(0)),
        );
    }
    row("validate", time(repeats, || s.validate().len()));

    let model = s.model().clone();
    row(
        "solids of the model",
        time(repeats, || {
            app_api::model_solids::build(&model).solids.len()
        }),
    );
    let geom = app_api::model_solids::build(&model);
    row(
        "tessellation",
        time(repeats, || render3d::Tessellation::new(&geom)),
    );
    let tess = render3d::Tessellation::new(&geom);
    row(
        "scene mesh",
        time(repeats, || {
            render3d::SceneMesh::build_styled(
                &tess,
                &BTreeSet::new(),
                &mut |_| Some(render3d::SolidStyle::default()),
                solids::DetailLevel::Fine,
                solids::VisualStyle::Textures,
            )
            .spans
            .len()
        }),
    );
    row(
        "solids with reinforcement",
        time(repeats, || {
            app_api::model_solids::build_with_rebar(&model).solids.len()
        }),
    );

    // an edit as the properties panel makes it: one member takes another rotation
    let member = model
        .elements
        .values()
        .find(|e| e.axis().is_some())
        .map(|e| e.id.to_string());
    if let Some(member) = member {
        let mut turn = 0.0;
        row(
            "edit (plan, validate, commit, save)",
            time(repeats, || {
                turn = if turn == 0.0 { 90.0 } else { 0.0 };
                let cmd: Command = serde_json::from_value(serde_json::json!({
                    "op": "set_rotation", "element": member, "degrees": turn
                }))
                .expect("command");
                s.execute(&[cmd], &ExecContext::local_human(Origin::Script, "perf"))
                    .map(|o| o.revision)
            }),
        );
    }

    println!("\n## session queries (the heavy ones stay out of the frames)");
    s.analyze();
    row("validate", time(repeats, || s.validate().len()));
    row("proposals", time(repeats, || s.proposals().len()));
    row("summary", time(repeats, || s.summary().revision));
    row(
        "copy of the analysis results",
        time(repeats, || s.analyze().clone()),
    );
    row("copy of the model", time(repeats, || s.model().clone()));
    row(
        "combination notes",
        time(repeats, || s.combination_notes().len()),
    );
    let model = s.model().clone();
    row(
        "connection pieces of every connection",
        time(repeats, || {
            model
                .elements
                .values()
                .map(|e| app_api::parts3d::connection_pieces(&model, e).len())
                .sum::<usize>()
        }),
    );
    row(
        "bounds of the view",
        time(repeats, || ui_shell::viewport::view_bounds(&model)),
    );

    println!(
        "
## frames of the app (no GPU: layout, painting and tessellation)"
    );
    frames(&path, repeats);

    let _ = std::fs::remove_dir_all(&dir);
}

/// Runs the app on the project without a window and times its frames: the first one, the
/// frames until the analysis (on its own thread) and the design checks of the project are on
/// screen, then idle frames and frames with the pointer moving over the model view, which is
/// what hovering or orbiting costs.
fn frames(path: &std::path::Path, repeats: usize) {
    use ui_shell::app::{Args, StructureApp};
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = StructureApp::new(
        &cc,
        Args {
            file: Some(path.to_path_buf()),
            lang: None,
        },
    );
    let mut frame = eframe::Frame::_new_kittest();
    let mut run = |app: &mut StructureApp, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1920.0, 1080.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut frame));
        // no renderer takes the textures (fonts, icons)
        out.textures_delta.clear();
        ctx.tessellate(out.shapes, out.pixels_per_point).len()
    };
    row("first frame", time(1, || run(&mut app, vec![])));
    let started = Instant::now();
    let mut waited = 0;
    while app.analyzing() {
        std::thread::sleep(Duration::from_millis(2));
        run(&mut app, vec![]);
        waited += 1;
    }
    row(
        &format!("until the results show ({waited} frames)"),
        started.elapsed(),
    );
    // let the layout settle
    for _ in 0..5 {
        run(&mut app, vec![]);
    }
    row(
        "idle frame",
        time(repeats.max(20), || run(&mut app, vec![])),
    );
    let mut x = 700.0;
    row(
        "frame with the pointer over the view",
        time(repeats.max(20), || {
            x += 3.0;
            run(
                &mut app,
                vec![egui::Event::PointerMoved(egui::pos2(x, 500.0))],
            )
        }),
    );
}
