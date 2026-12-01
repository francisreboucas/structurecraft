//! Normal combinations per ABNT NBR 8681 (simplified for the MVP).
//!
//! ELU (ULS): γg·ΣG + γq·Q1 + γq·Σψ0·Qj (each variable action taken as the leading one),
//! γg = γq = 1.4. Every combination led by wind also gets a twin with the permanent actions
//! favourable, γg = 1.0 (Table 1), and no other variable action (taken as 0 when favourable):
//! 1.0·ΣG + 1.4·W, for uplift, overturning and tension. The twins follow the other ELU
//! combinations in the same numbering.
//! ELS (SLS) quasi-permanent: ΣG + Σψ2·Qj (ψ2 = 0.3 live load; 0 wind).
//! Factors differentiated by action type (steel structures, precast…)
//! are left for Phase 2 (per-code tables + user choice).

use core_bim::{Combination, LimitState, LoadCase, LoadNature};

const GAMMA_G: f64 = 1.4;
/// γg of favourable permanent actions (Table 1).
const GAMMA_G_FAV: f64 = 1.0;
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
        let mut twins = Vec::new();
        for (i, principal) in var.iter().enumerate() {
            let mut f = base_uls.clone();
            for (j, v) in var.iter().enumerate() {
                let k = if i == j {
                    GAMMA_Q
                } else {
                    GAMMA_Q * psi0(v.nature)
                };
                f.push((v.id.clone(), k));
            }
            // permanent actions favourable, other variable actions 0
            if principal.nature == LoadNature::Wind {
                let mut t: Vec<(String, f64)> =
                    perm.iter().map(|c| (c.id.clone(), GAMMA_G_FAV)).collect();
                t.push((principal.id.clone(), GAMMA_Q));
                if t != f {
                    twins.push(t);
                }
            }
            out.push(Combination {
                name: format!("ELU{}: {}", i + 1, label(&f)),
                limit_state: LimitState::Uls,
                factors: f,
            });
        }
        for t in twins {
            out.push(Combination {
                name: format!("ELU{}: {}", out.len() + 1, label(&t)),
                limit_state: LimitState::Uls,
                factors: t,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn case(id: &str, nature: LoadNature) -> LoadCase {
        LoadCase {
            id: id.into(),
            nature,
            description: String::new(),
        }
    }

    /// NBR 8681 Table 1: γg = 1.4 unfavourable, 1.0 favourable; γq = 1.4; wind ψ0 = 0.6.
    #[test]
    fn wind_led_combination_has_a_favourable_permanent_twin() {
        let cases = [
            case("G", LoadNature::Permanent),
            case("Q", LoadNature::Variable),
            case("W1", LoadNature::Wind),
        ];
        let names: Vec<_> = normal_combinations(&cases)
            .into_iter()
            .filter(|c| c.limit_state == LimitState::Uls)
            .map(|c| c.name)
            .collect();
        assert_eq!(
            names,
            [
                "ELU1: 1.40G+1.40Q+0.84W1",
                "ELU2: 1.40G+0.98Q+1.40W1",
                "ELU3: 1.00G+1.40W1",
            ]
        );
    }

    #[test]
    fn no_twin_without_wind() {
        let cases = [
            case("G", LoadNature::Permanent),
            case("Q", LoadNature::Variable),
        ];
        let uls = normal_combinations(&cases)
            .into_iter()
            .filter(|c| c.limit_state == LimitState::Uls)
            .count();
        assert_eq!(uls, 1);
    }
}
