//! Normal combinations per ABNT NBR 8681 (simplified for the MVP).
//!
//! ELU (ULS): γg·ΣG + γq·Q1 + γq·Σψ0·Qj (each variable action taken as the leading one),
//! γg = γq = 1.4.
//! ELS (SLS) quasi-permanent: ΣG + Σψ2·Qj (ψ2 = 0.3 live load; 0 wind).
//! Factors differentiated by action type (steel structures, precast…)
//! are left for Phase 2 (per-code tables + user choice).

use core_bim::{Combination, LimitState, LoadCase, LoadNature};

const GAMMA_G: f64 = 1.4;
const GAMMA_Q: f64 = 1.4;

fn psi0(n: LoadNature) -> f64 {
    match n {
        LoadNature::Wind => 0.6,
        _ => 0.7,
    }
}

fn psi2(n: LoadNature) -> f64 {
    match n {
        LoadNature::Wind => 0.0,
        _ => 0.3,
    }
}

fn label(factors: &[(String, f64)]) -> String {
    factors
        .iter()
        .map(|(c, f)| format!("{f:.2}{c}"))
        .collect::<Vec<_>>()
        .join("+")
}

pub fn normal_combinations(cases: &[LoadCase]) -> Vec<Combination> {
    let perm: Vec<&LoadCase> = cases
        .iter()
        .filter(|c| c.nature == LoadNature::Permanent)
        .collect();
    let var: Vec<&LoadCase> = cases
        .iter()
        .filter(|c| matches!(c.nature, LoadNature::Variable | LoadNature::Wind))
        .collect();
    let base_uls: Vec<(String, f64)> = perm.iter().map(|c| (c.id.clone(), GAMMA_G)).collect();

    let mut out = Vec::new();
    if var.is_empty() {
        out.push(Combination {
            name: format!("ELU1: {}", label(&base_uls)),
            limit_state: LimitState::Uls,
            factors: base_uls,
        });
    } else {
        for (i, _principal) in var.iter().enumerate() {
            let mut f = base_uls.clone();
            for (j, v) in var.iter().enumerate() {
                let k = if i == j {
                    GAMMA_Q
                } else {
                    GAMMA_Q * psi0(v.nature)
                };
                f.push((v.id.clone(), k));
            }
            out.push(Combination {
                name: format!("ELU{}: {}", i + 1, label(&f)),
                limit_state: LimitState::Uls,
                factors: f,
            });
        }
    }
    let mut qp: Vec<(String, f64)> = perm.iter().map(|c| (c.id.clone(), 1.0)).collect();
    qp.extend(
        var.iter()
            .filter(|v| psi2(v.nature) > 0.0)
            .map(|v| (v.id.clone(), psi2(v.nature))),
    );
    out.push(Combination {
        name: format!("ELS-QP: {}", label(&qp)),
        limit_state: LimitState::Sls,
        factors: qp,
    });
    out
}
