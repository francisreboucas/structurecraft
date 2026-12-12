//! Builder API, validation and analytical checks.

use nonlinear_truss::{Material, Model, ModelError, PerStep, Quantity, Termination, XLimit};

const ELASTIC: Material = Material::Elastic {
    youngs_modulus: 1.0,
};

/// One bar along x, fixed at node 1, pulled at node 2.
fn bar(force: f64) -> Model {
    let mut m = Model::new();
    m.add_node(1, [0.0; 3])
        .add_node(2, [2.0, 0.0, 0.0])
        .add_element(1, [1, 2], 0.5, ELASTIC)
        .add_boundary(1, [false; 3])
        .add_boundary(2, [true, false, false])
        .add_force(2, [force, 0.0, 0.0]);
    m
}

#[test]
fn axial_bar_matches_closed_form() {
    // N = E A (λ − 1) along the axis: at load λ·F the displacement is u = λ F L / (E A)
    let sol = bar(1.0).run().unwrap();
    assert_eq!(sol.steps[0].termination, Termination::IncrementsExhausted);
    assert_eq!(sol.increments.len(), 51);
    for inc in &sol.increments[1..] {
        assert!(inc.converged);
        let u = inc.displacements[1][0];
        assert!((u - inc.lpf * 1.0 * 2.0 / 0.5).abs() < 1e-10);
        assert!((inc.elements[0].force - inc.lpf).abs() < 1e-10);
        // equilibrium: internal force equals the applied force at the free DOF
        assert!((inc.internal_forces[1][0] - inc.external_forces[1][0]).abs() < 1e-8);
    }
    assert_eq!(sol.active_dofs, vec![(2, 0)]);
}

#[test]
fn xlimit_ends_the_step() {
    let mut m = bar(1.0);
    m.settings.xlimit = PerStep::All(Some(XLimit {
        component: 0,
        max: 0.1,
    }));
    let sol = m.run().unwrap();
    assert_eq!(sol.steps[0].termination, Termination::LimitReached);
    assert!(sol.last().lpf > 0.1);
    let h = sol
        .history((2, 2), Quantity::Displacement(0), Quantity::Lpf)
        .unwrap();
    assert_eq!(h.len(), sol.increments.len());
    assert_eq!(
        sol.path(sol.increments.len() - 1, &[1, 2], Quantity::Displacement(0))
            .unwrap()[0],
        0.0
    );
}

#[test]
fn later_steps_keep_the_load_of_earlier_ones() {
    let mut m = Model::new();
    m.add_node(1, [0.0; 3])
        .add_node(2, [1.0, 0.0, 0.0])
        .add_element(1, [1, 2], 1.0, ELASTIC)
        .add_boundary(1, [false; 3])
        .add_boundary(2, [true, false, false])
        .add_force_steps(2, vec![[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]]);
    m.settings.incs = PerStep::Each(vec![5, 3]);
    let sol = m.run().unwrap();
    assert_eq!(sol.steps.len(), 2);
    assert!((sol.steps[0].lpf_end - 0.1).abs() < 1e-12);
    let last = sol.last();
    assert_eq!(last.step, 2);
    // 0.1 · (+1) kept, then 0.06 · (−1)
    assert!((last.external_forces[1][0] - 0.04).abs() < 1e-12);
    assert!((last.elements[0].force - 0.04).abs() < 1e-10);
}

#[test]
fn json_round_trip_with_defaults() {
    let m: Model = serde_json::from_str(
        r#"{
            "nodes": [{"label": 1, "coord": [0, 0, 0]}, {"label": 2, "coord": [1, 0, 0]}],
            "elements": [{"label": 1, "conn": [1, 2], "area": 1,
                          "material": {"type": "elastic", "youngs_modulus": 1}}],
            "boundaries": [{"node": 1, "free": [false, false, false]},
                           {"node": 2, "free": [true, false, false]}],
            "forces": [{"node": 2, "steps": [[1, 0, 0]]}],
            "settings": {"incs": 3, "xlimit": null}
        }"#,
    )
    .unwrap();
    assert_eq!(m.settings.incs, PerStep::All(3));
    assert_eq!(m.settings.du, 0.02);
    let back: Model = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
    assert_eq!(back, m);
    assert_eq!(m.run().unwrap().increments.len(), 4);
}

#[test]
fn invalid_models_are_rejected() {
    let mut m = bar(1.0);
    m.elements[0].conn = [1, 9];
    assert_eq!(
        m.run().unwrap_err(),
        ModelError::UnknownElementNode {
            element: 1,
            node: 9
        }
    );

    let mut m = bar(1.0);
    m.nodes[1].coord = [0.0; 3];
    assert_eq!(m.run().unwrap_err(), ModelError::ZeroLength(1));

    let mut m = bar(1.0);
    m.add_boundary(2, [false; 3]);
    assert_eq!(m.run().unwrap_err(), ModelError::DuplicateBoundary(2));

    let mut m = bar(1.0);
    m.boundaries[1].free = [false; 3];
    assert_eq!(m.run().unwrap_err(), ModelError::NoActiveDof);

    let mut m = bar(1.0);
    m.settings.j_fixed = true;
    assert!(matches!(m.run(), Err(ModelError::InvalidSettings(_))));
    m.settings.j0 = Some(3); // only 1 active DOF + LPF
    assert!(matches!(m.run(), Err(ModelError::InvalidSettings(_))));
    m.settings.j0 = Some(-1);
    assert!(m.run().is_ok());

    let mut m = bar(1.0);
    m.add_force_steps(1, vec![[0.0; 3], [0.0; 3]]);
    m.settings.incs = PerStep::Each(vec![5]);
    assert!(matches!(m.run(), Err(ModelError::InvalidSettings(_))));
}

#[test]
fn unstable_mechanism_reports_failure() {
    // a bar free across its axis has no transverse stiffness: the Jacobian is singular
    let mut m = bar(1.0);
    m.boundaries[1].free = [true, true, false];
    m.forces[0].steps[0] = [0.0, 1.0, 0.0];
    let sol = m.run().unwrap();
    assert!(sol.steps[0].termination.is_error());
    assert!(!sol.last().converged);
}
