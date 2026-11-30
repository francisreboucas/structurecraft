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
    // frequent combinations (NBR 8681 5.1.5.2): Fgk + ψ1·Fq1k + Σ ψ2·Fqjk
    if var.is_empty() {
        out.push(Combination {
            name: format!("ELS-FREQ: {}", label(&qp_base(&perm))),
            limit_state: LimitState::Frequent,
            factors: qp_base(&perm),
        });
    }
    for i in 0..var.len() {
        let mut f = qp_base(&perm);
        for (j, v) in var.iter().enumerate() {
            let k = if i == j {
                psi1(v.nature)
            } else {
                psi2(v.nature)
            };
            if k > 0.0 {
                f.push((v.id.clone(), k));
            }
        }
        out.push(Combination {
            name: format!("ELS-FREQ{}: {}", i + 1, label(&f)),
            limit_state: LimitState::Frequent,
            factors: f,
        });
    }
    // rare combinations (NBR 8681 5.1.5.3): Fgk + Fq1k + Σ ψ1·Fqjk
    let base: Vec<(String, f64)> = perm.iter().map(|c| (c.id.clone(), 1.0)).collect();
    if var.is_empty() {
        out.push(Combination {
            name: format!("ELS-RARA: {}", label(&base)),
            limit_state: LimitState::Characteristic,
            factors: base.clone(),
        });
    }
    for i in 0..var.len() {
        let mut f = base.clone();
        for (j, v) in var.iter().enumerate() {
            let k = if i == j { 1.0 } else { psi1(v.nature) };
            if k > 0.0 {
                f.push((v.id.clone(), k));
            }
        }
        out.push(Combination {
            name: format!("ELS-RARA{}: {}", i + 1, label(&f)),
            limit_state: LimitState::Characteristic,
            factors: f,
        });
    }
    out
}

fn qp_base(perm: &[&LoadCase]) -> Vec<(String, f64)> {
    perm.iter().map(|c| (c.id.clone(), 1.0)).collect()
}

/// Frequent factor ψ1 (Table 6): wind 0.3, other variable actions 0.4.
fn psi1(n: LoadNature) -> f64 {
    match n {
        LoadNature::Wind => 0.3,
        _ => 0.4,
    }
}
