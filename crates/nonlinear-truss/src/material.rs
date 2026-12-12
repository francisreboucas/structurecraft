//! Uniaxial material models (TrussPy `umat_el` and `umat_elplast_iso`).

use serde::{Deserialize, Serialize};

/// Constitutive model of a truss element: stress as a function of the nominal strain.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Material {
    /// Linear elastic: `σ = E ε`.
    Elastic { youngs_modulus: f64 },
    /// Elastic-plastic with linear isotropic hardening: yield at `yield_stress`, plastic
    /// tangent `E K / (E + K)` with hardening modulus `K`.
    ElastoPlasticIsotropic {
        youngs_modulus: f64,
        hardening_modulus: f64,
        yield_stress: f64,
    },
}

/// Result of a stress update.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StressUpdate {
    pub stress: f64,
    /// Consistent tangent `dσ/dε`.
    pub tangent: f64,
    /// Trial state variables: `[current yield stress (0 = not yet set), plastic strain]`.
    pub state: [f64; 2],
}

/// `np.sign`: zero for zero.
pub(crate) fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

impl Material {
    pub(crate) fn is_valid(&self) -> bool {
        match *self {
            Material::Elastic { youngs_modulus } => youngs_modulus.is_finite(),
            Material::ElastoPlasticIsotropic {
                youngs_modulus,
                hardening_modulus,
                yield_stress,
            } => {
                youngs_modulus.is_finite()
                    && hardening_modulus.is_finite()
                    && yield_stress.is_finite()
                    && yield_stress > 0.0
                    && youngs_modulus + hardening_modulus != 0.0
            }
        }
    }

    /// Stress at total strain `strain`, starting from the committed `state`.
    pub(crate) fn update(&self, strain: f64, state: [f64; 2]) -> StressUpdate {
        match *self {
            Material::Elastic { youngs_modulus: e } => StressUpdate {
                stress: e * strain,
                tangent: e,
                state,
            },
            Material::ElastoPlasticIsotropic {
                youngs_modulus: e,
                hardening_modulus: k,
                yield_stress: sy,
            } => {
                let eps_pl_0 = state[1];
                let yield_0 = if state[0] == 0.0 { sy } else { state[0] };

                let stress_trial = e * (strain - eps_pl_0);
                let f_trial = stress_trial.abs() - yield_0;

                let (stress, eps_pl_1, tangent, delta_gamma) = if f_trial <= 0.0 {
                    (stress_trial, eps_pl_0, e, 0.0)
                } else {
                    let dg = f_trial / (e + k);
                    (
                        (1.0 - dg * e / stress_trial.abs()) * stress_trial,
                        eps_pl_0 + dg * sign(stress_trial),
                        e * k / (e + k),
                        dg,
                    )
                };
                StressUpdate {
                    stress,
                    tangent,
                    state: [yield_0 + k * delta_gamma, eps_pl_1],
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elastic_is_linear() {
        let m = Material::Elastic {
            youngs_modulus: 200.0,
        };
        let u = m.update(0.01, [0.0; 2]);
        assert_eq!(u.stress, 2.0);
        assert_eq!(u.tangent, 200.0);
    }

    #[test]
    fn plastic_return_mapping_and_unloading() {
        let m = Material::ElastoPlasticIsotropic {
            youngs_modulus: 1.0,
            hardening_modulus: 0.1,
            yield_stress: 0.1,
        };
        // elastic below yield
        let u = m.update(0.05, [0.0; 2]);
        assert_eq!(u.stress, 0.05);
        assert_eq!(u.tangent, 1.0);
        // plastic: trial 0.3, f = 0.2, Δγ = 0.2 / 1.1
        let u = m.update(0.3, [0.0; 2]);
        let dg = 0.2 / 1.1;
        assert!((u.stress - (0.3 - dg)).abs() < 1e-15);
        assert!((u.tangent - 0.1 / 1.1).abs() < 1e-15);
        assert!((u.state[0] - (0.1 + 0.1 * dg)).abs() < 1e-15);
        assert!((u.state[1] - dg).abs() < 1e-15);
        // unloading from that state is elastic with the plastic strain kept
        let v = m.update(0.25, u.state);
        assert!((v.stress - (0.25 - dg)).abs() < 1e-15);
        assert_eq!(v.tangent, 1.0);
        assert_eq!(v.state, u.state);
    }
}
