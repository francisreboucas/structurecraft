//! `stcad truss`: nonlinear truss analysis with path following (`nonlinear-truss`, a port of
//! TrussPy). Works on a standalone JSON model, independent of `.stcad` projects.

use std::path::PathBuf;
use std::process::ExitCode;

use app_api::ApiError;
use clap::Subcommand;
use nonlinear_truss::{Model, Solution};

#[derive(Subcommand)]
pub enum TrussCmd {
    /// Runs a truss model (JSON: nodes, elements, boundaries, forces, settings) and prints the
    /// end of each load step; `--out` writes every increment as JSON. Exit status 1 when a
    /// step stops because the solver failed.
    Run {
        model: PathBuf,
        /// Writes the full solution (all increments) to this JSON file.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Writes an example model (a shallow two-bar truss that snaps through) to start from.
    Example { out: PathBuf },
}

fn io(path: &std::path::Path, e: impl std::fmt::Display) -> ApiError {
    ApiError::Other(format!("{}: {e}", path.display()))
}

pub fn run(cmd: &TrussCmd, json: bool) -> Result<ExitCode, ApiError> {
    match cmd {
        TrussCmd::Example { out } => {
            let text = serde_json::to_string_pretty(&example()).expect("serializable");
            std::fs::write(out, text + "\n").map_err(|e| io(out, e))?;
            println!("{}", out.display());
            Ok(ExitCode::SUCCESS)
        }
        TrussCmd::Run { model, out } => {
            let text = std::fs::read_to_string(model).map_err(|e| io(model, e))?;
            let m: Model = serde_json::from_str(&text).map_err(|e| io(model, e))?;
            let sol = m.run().map_err(|e| io(model, e))?;
            if let Some(out) = out {
                let text = serde_json::to_string(&sol).expect("serializable");
                std::fs::write(out, text).map_err(|e| io(out, e))?;
            }
            let failed = sol.steps.iter().any(|s| s.termination.is_error());
            if json {
                println!("{}", summary_json(&sol));
            } else {
                print_summary(&sol);
            }
            Ok(if failed {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            })
        }
    }
}

fn summary_json(sol: &Solution) -> serde_json::Value {
    let last = sol.last();
    serde_json::json!({
        "steps": sol.steps,
        "increments": sol.increments.len() - 1,
        "final": {
            "lpf": last.lpf,
            "converged": last.converged,
            "displacements": sol.node_labels.iter().zip(&last.displacements)
                .map(|(n, u)| serde_json::json!({"node": n, "u": u}))
                .collect::<Vec<_>>(),
            "elements": last.elements,
        }
    })
}

fn print_summary(sol: &Solution) {
    for s in &sol.steps {
        println!(
            "step {}: {} increments, LPF {:.6}, {}",
            s.step,
            s.increments,
            s.lpf_end,
            match s.termination {
                nonlinear_truss::Termination::IncrementsExhausted => "all increments used",
                nonlinear_truss::Termination::LimitReached => "limit reached",
                nonlinear_truss::Termination::RecyclesExhausted =>
                    "stopped: no convergence, maximum recycles reached",
                nonlinear_truss::Termination::NotConverged =>
                    "stopped: no convergence, control component unchanged",
            }
        );
    }
    let last = sol.last();
    println!("final state (LPF {:.6}):", last.lpf);
    for (n, u) in sol.node_labels.iter().zip(&last.displacements) {
        println!(
            "  node {n:>4}  u = [{:>12.5e} {:>12.5e} {:>12.5e}]",
            u[0], u[1], u[2]
        );
    }
    for e in &last.elements {
        println!(
            "  element {:>4}  N = {:>12.5e}  stress = {:>12.5e}  stretch = {:.6}",
            e.label, e.force, e.stress, e.stretch
        );
    }
}

fn example() -> Model {
    use nonlinear_truss::{Material, PerStep, XLimit};
    let mut m = Model::new();
    let steel = Material::Elastic {
        youngs_modulus: 1.0,
    };
    m.add_node(1, [0.0, 0.0, 0.0])
        .add_node(2, [1.0, 0.0, 0.25])
        .add_node(3, [2.0, 0.0, 0.0])
        .add_element(1, [1, 2], 1.0, steel)
        .add_element(2, [2, 3], 1.0, steel)
        .add_boundary(1, [false, false, false])
        .add_boundary(2, [false, false, true])
        .add_boundary(3, [false, false, false])
        .add_force(2, [0.0, 0.0, -1.0]);
    m.settings.incs = PerStep::All(60);
    m.settings.du = 0.02;
    m.settings.dlpf = 0.002;
    m.settings.stepcontrol = true;
    m.settings.xlimit = PerStep::All(Some(XLimit {
        component: 1,
        max: 0.6,
    }));
    m
}
