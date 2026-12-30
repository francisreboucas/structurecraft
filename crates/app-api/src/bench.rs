//! Versioned benchmarks: models with reference results and their sources, run by
//! `stcad bench` and CI. A benchmark file is JSON:
//!
//! ```json
//! { "version": 1, "name": "…", "source": "…", "workspace": "<environment id>",
//!   "solver": "frame", "self_weight": false,
//!   "commands": [ …the same commands as `stcad apply`… ],
//!   "expect": [
//!     { "element": "B1", "result": "m_pos", "combination": "ELU", "value": 63000, "tol": 0.001 },
//!     { "element": "B1", "check": "check.bending", "code": "nbr8800", "field": "capacity",
//!       "value": 97570, "tol": 0.001 } ] }
//! ```
//!
//! `result` reads the analysis (`n`, `v_max`, `v_minor`, `m_max`, `m_pos`, `m_neg`, `m_minor`,
//! `deflection`, and `torsion`, the largest torsion along the member) of the first combination
//! whose name starts with `combination`; `check` reads a
//! design check's `demand`, `capacity` or `utilization`. A joint displacement is read with
//! `{"node": [x, y, z], "dof": "ux" | "uy" | "uz" | "rx" | "ry" | "rz", "combination": …}`
//! (global axes; m and rad), with no `element`. `tol` is relative.

use serde::{Deserialize, Serialize};

use crate::{ApiError, Command, ExecContext, Session, SlabModel, SolverKind};

pub const BENCH_VERSION: u32 = 1;

#[derive(Debug, Clone, Deserialize)]
pub struct Benchmark {
    pub version: u32,
    pub name: String,
    pub source: String,
    #[serde(default = "default_ws")]
    pub workspace: String,
    #[serde(default = "default_solver")]
    pub solver: String,
    /// How slabs are analysed: "grillage" (default) or "shell" (RFC 0023).
    #[serde(default)]
    pub slabs: SlabModel,
    #[serde(default = "yes")]
    pub self_weight: bool,
    pub commands: Vec<Command>,
    pub expect: Vec<Expect>,
}

fn default_ws() -> String {
    crate::workspace::default_id().to_string()
}
fn default_solver() -> String {
    "frame".into()
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct Expect {
    #[serde(default)]
    pub element: String,
    /// Joint position (m) and degree of freedom of a displacement expectation.
    #[serde(default)]
    pub node: Option<[f64; 3]>,
    #[serde(default)]
    pub dof: Option<String>,
    #[serde(default)]
    pub result: Option<String>,
    #[serde(default)]
    pub combination: Option<String>,
    #[serde(default)]
    pub check: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub field: Option<String>,
    pub value: f64,
    pub tol: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Outcome {
    pub label: String,
    pub expected: f64,
    pub got: Option<f64>,
    pub tol: f64,
    pub pass: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BenchReport {
    pub name: String,
    pub source: String,
    pub outcomes: Vec<Outcome>,
    pub error: Option<String>,
}

impl BenchReport {
    pub fn passed(&self) -> bool {
        self.error.is_none() && self.outcomes.iter().all(|o| o.pass)
    }
}

/// Builds the model of a benchmark and compares its results with the references.
pub fn run(b: &Benchmark) -> BenchReport {
    let mut report = BenchReport {
        name: b.name.clone(),
        source: b.source.clone(),
        outcomes: vec![],
        error: None,
    };
    let fail = |mut r: BenchReport, e: String| {
        r.error = Some(e);
        r
    };
    if b.version > BENCH_VERSION {
        return fail(
            report,
            format!(
                "benchmark version {} is newer than {BENCH_VERSION}",
                b.version
            ),
        );
    }
    let mut s = Session::new_in(&b.name, "en-US", &b.workspace);
    match b.solver.parse::<SolverKind>() {
        Ok(k) => s.set_solver(k),
        Err(e) => return fail(report, e),
    }
    s.set_slab_model(b.slabs);
    s.set_self_weight(b.self_weight);
    let ctx = ExecContext::local_human(core_bim::Origin::Script, "benchmark");
    if let Err(e) = s.execute(&b.commands, &ctx) {
        return fail(report, e.to_string());
    }
    let results = s.analyze().clone();
    if let Some(w) = results.warnings.iter().find(|w| w.starts_with("mechanism")) {
        return fail(report, w.clone());
    }
    for x in &b.expect {
        if let Some([px, py, pz]) = x.node {
            let p = core_bim::Point3::new(px, py, pz);
            let comb = x.combination.clone().unwrap_or_default();
            let dof = x.dof.clone().unwrap_or_default();
            let d = ["ux", "uy", "uz", "rx", "ry", "rz"]
                .iter()
                .position(|n| *n == dof);
            let got = d.and_then(|d| {
                results
                    .nodes
                    .iter()
                    .find(|n| {
                        n.combination.starts_with(&comb)
                            && n.position.approx_eq(&p, &core_bim::Tolerance::default())
                    })
                    .map(|n| n.u[d])
            });
            let pass = got.is_some_and(|g| (g - x.value).abs() <= x.tol * x.value.abs().max(1e-12));
            report.outcomes.push(Outcome {
                label: format!("node ({px}, {py}, {pz}) {dof} [{comb}]"),
                expected: x.value,
                got,
                tol: x.tol,
                pass,
            });
            continue;
        }
        let id = match s.model().resolve(&x.element) {
            Ok(id) => id,
            Err(e) => return fail(report, e.to_string()),
        };
        let (label, got) = if let Some(field) = &x.result {
            let comb = x.combination.clone().unwrap_or_default();
            let r = results
                .for_element(id)
                .find(|r| r.combination.starts_with(&comb));
            let got = r.and_then(|r| match field.as_str() {
                "n" => Some(r.n),
                "v_max" => Some(r.v_max),
                "m_max" => Some(r.m_max),
                "m_pos" => Some(r.m_pos),
                "m_neg" => Some(r.m_neg),
                "m_minor" => Some(r.m_minor),
                "v_minor" => Some(r.v_minor),
                "deflection" => Some(r.deflection),
                "torsion" => r
                    .stations
                    .iter()
                    .map(|s| s.t)
                    .max_by(|a, b| a.abs().total_cmp(&b.abs())),
                _ => None,
            });
            (format!("{} {field} [{comb}]", x.element), got)
        } else if let Some(check) = &x.check {
            let code = x.code.clone().unwrap_or_else(|| "nbr8800".into());
            let field = x.field.clone().unwrap_or_else(|| "capacity".into());
            let checks: Result<Vec<_>, ApiError> = s.check(&code);
            let got = checks.ok().and_then(|cs| {
                cs.into_iter()
                    .find(|c| c.element == id && &c.check == check)
                    .and_then(|c| match field.as_str() {
                        "demand" => Some(c.demand),
                        "capacity" => Some(c.capacity),
                        "utilization" => Some(c.utilization),
                        _ => None,
                    })
            });
            (format!("{} {check} {field} ({code})", x.element), got)
        } else {
            return fail(report, "an expectation needs `result` or `check`".into());
        };
        let pass = got.is_some_and(|g| (g - x.value).abs() <= x.tol * x.value.abs().max(1e-12));
        report.outcomes.push(Outcome {
            label,
            expected: x.value,
            got,
            tol: x.tol,
            pass,
        });
    }
    report
}

/// Runs every `*.json` benchmark in a folder (sorted by name).
pub fn run_dir(dir: &std::path::Path) -> Result<Vec<BenchReport>, ApiError> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| ApiError::Other(format!("{}: {e}", dir.display())))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    let mut out = vec![];
    for f in files {
        let text = std::fs::read_to_string(&f).map_err(|e| ApiError::Other(e.to_string()))?;
        match serde_json::from_str::<Benchmark>(&text) {
            Ok(b) => out.push(run(&b)),
            Err(e) => out.push(BenchReport {
                name: f.display().to_string(),
                source: String::new(),
                outcomes: vec![],
                error: Some(format!("invalid benchmark: {e}")),
            }),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn repository_benchmarks_pass() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks");
        let reports = super::run_dir(&dir).unwrap();
        assert!(reports.len() >= 5, "{} benchmarks", reports.len());
        for r in &reports {
            assert!(
                r.passed(),
                "{}: {:?} {:?}",
                r.name,
                r.error,
                r.outcomes.iter().filter(|o| !o.pass).collect::<Vec<_>>()
            );
        }
    }
}
