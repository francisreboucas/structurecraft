//! Parity with TrussPy 3.0.1: each fixture holds a model and the results TrussPy produced for it
//! (generated with `tests/fixtures/README.md`). The port must follow the same equilibrium path:
//! same number of increments, same LPF, displacements and element forces.

use nonlinear_truss::{Model, Quantity, Termination};
use serde::Deserialize;

#[derive(Deserialize)]
struct Expected {
    step_lpf_end: Vec<f64>,
    increments: Vec<ExpectedIncrement>,
}

#[derive(Deserialize)]
struct ExpectedIncrement {
    lpf: f64,
    u: Vec<[f64; 3]>,
    r: Vec<[f64; 3]>,
    element_force: Vec<f64>,
    element_stress: Vec<f64>,
    stretch: Vec<f64>,
}

#[derive(Deserialize)]
struct Fixture {
    model: Model,
    expected: Expected,
}

fn load(name: &str) -> Fixture {
    let path = format!("{}/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn close(a: f64, b: f64, what: &str) {
    let tol = 1e-8 * (1.0 + b.abs());
    assert!((a - b).abs() <= tol, "{what}: got {a}, TrussPy {b}");
}

fn check(name: &str) -> nonlinear_truss::Solution {
    let fx = load(name);
    let sol = fx.model.run().expect("model is valid");
    let exp = &fx.expected;
    assert_eq!(
        sol.increments.len(),
        exp.increments.len(),
        "{name}: number of increments"
    );
    for (i, (got, want)) in sol.increments.iter().zip(&exp.increments).enumerate() {
        let at = |w: &str| format!("{name} inc {i} {w}");
        close(got.lpf, want.lpf, &at("lpf"));
        for (n, (g, w)) in got.displacements.iter().zip(&want.u).enumerate() {
            for c in 0..3 {
                close(g[c], w[c], &at(&format!("u[{n}][{c}]")));
            }
        }
        for (n, (g, w)) in got.internal_forces.iter().zip(&want.r).enumerate() {
            for c in 0..3 {
                close(g[c], w[c], &at(&format!("r[{n}][{c}]")));
            }
        }
        for (k, e) in got.elements.iter().enumerate() {
            close(e.force, want.element_force[k], &at(&format!("N[{k}]")));
            close(e.stress, want.element_stress[k], &at(&format!("S[{k}]")));
            // TrussPy reports stretch 0 for the initial state; the port reports 1
            if i > 0 {
                close(e.stretch, want.stretch[k], &at(&format!("stretch[{k}]")));
            }
        }
    }
    assert_eq!(sol.steps.len(), exp.step_lpf_end.len(), "{name}: steps");
    for (s, want) in sol.steps.iter().zip(&exp.step_lpf_end) {
        close(s.lpf_end, *want, &format!("{name} step {} lpf_end", s.step));
    }
    sol
}

#[test]
fn nta_a_3d_truss_with_step_control() {
    let sol = check("nta_a");
    assert!(sol.increments[1..].iter().all(|i| i.converged));
}

#[test]
fn adv_a_space_truss() {
    check("adv_a");
}

#[test]
fn e10x_four_steps_elastic_plastic() {
    let sol = check("e10x");
    assert_eq!(sol.steps.len(), 4);
    // the plastic bars keep a permanent deformation: the state is non-zero
    assert!(sol.last().elements.iter().any(|e| e.state[1] != 0.0));
}

#[test]
fn von_mises_snap_through_to_the_limit() {
    let sol = check("von_mises");
    assert_eq!(sol.steps[0].termination, Termination::LimitReached);
    // the path passes the limit point, follows the unstable branch with a negative load and
    // stiffens again once the truss has snapped through (u_z < −2 · rise = −0.5)
    let path = sol
        .history((2, 2), Quantity::Displacement(2), Quantity::Lpf)
        .unwrap();
    let peak = path
        .iter()
        .take_while(|(u, _)| *u > -0.25)
        .map(|p| p.1)
        .fold(f64::MIN, f64::max);
    assert!(peak > 0.005 && peak < 0.006, "limit load {peak}");
    assert!(path.iter().any(|(_, l)| *l < 0.0));
    let (u_end, l_end) = *path.last().unwrap();
    assert!(u_end < -0.5 && l_end > peak);
}

#[test]
fn von_mises_plastic_displacement_control() {
    let sol = check("von_mises_plastic");
    let h = sol
        .history((2, 2), Quantity::Displacement(2), Quantity::Lpf)
        .unwrap();
    assert_eq!(h.len(), sol.increments.len());
    // displacement control with j0 = -1: node 2 moves down by du each increment
    for (i, (u, _)) in h.iter().enumerate() {
        close(*u, -0.025 * i as f64, "u_z");
    }
}

#[test]
fn stiffness_example_single_increment() {
    check("stiffness_example");
}
