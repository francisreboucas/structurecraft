//! Partial-factor load combinations for regional rule sets other than ABNT NBR 8681
//! (which keeps its own module): ASCE 7 (LRFD), EN 1990 (expression 6.10) and IS 875 / IS 456.
//!
//! Simplified for the MVP like NBR 8681: one ultimate combination per leading variable action,
//! companions with ψ0, and one serviceability combination for deflections. Rule sets live in
//! [`Rules`] so a workspace can declare which one it uses.

use core_bim::{Combination, LimitState, LoadCase, LoadNature};

/// Factors of a partial-factor combination rule.
#[derive(Debug, Clone, Copy)]
pub struct Rules {
    /// Prefix of ultimate combination names ("ULS", "LC").
    pub uls: &'static str,
    /// Name of the serviceability combination ("SLS-QP", "SLS").
    pub sls: &'static str,
    pub gamma_g: f64,
    pub gamma_q: f64,
    /// Companion factor of variable actions (live, wind) in ultimate combinations.
    pub psi0: f64,
    pub psi0_wind: f64,
    /// Factor of variable actions (live, wind) in the serviceability combination.
    pub psi2: f64,
    pub psi2_wind: f64,
    /// Extra ultimate combination with permanent actions alone (ASCE 7: 1.4D).
    pub dead_only: Option<f64>,
}

/// ASCE 7-22 LRFD (2.3.1): 1.4D; 1.2D + 1.6L (+ 0.5 companions); serviceability D + L.
pub const ASCE7_LRFD: Rules = Rules {
    uls: "LC",
    sls: "SLS",
    gamma_g: 1.2,
    gamma_q: 1.6,
    psi0: 0.5,
    psi0_wind: 0.5,
    psi2: 1.0,
    psi2_wind: 0.0,
    dead_only: Some(1.4),
};

/// EN 1990 expression 6.10 (buildings, Annex A1 recommended values): 1.35G + 1.5Q1 +
/// 1.5ψ0Qi (ψ0 = 0.7 imposed, 0.6 wind); quasi-permanent G + ψ2Q (ψ2 = 0.3, wind 0).
pub const EN1990: Rules = Rules {
    uls: "ULS",
    sls: "SLS-QP",
    gamma_g: 1.35,
    gamma_q: 1.5,
    psi0: 0.7,
    psi0_wind: 0.6,
    psi2: 0.3,
    psi2_wind: 0.0,
    dead_only: None,
};

/// IS 456 Table 18 / IS 875 (Part 5): 1.5(DL + LL); serviceability DL + LL.
pub const IS875: Rules = Rules {
    uls: "LC",
    sls: "SLS",
    gamma_g: 1.5,
    gamma_q: 1.5,
    psi0: 1.0,
    psi0_wind: 0.8,
    psi2: 1.0,
    psi2_wind: 0.0,
    dead_only: None,
};

fn label(factors: &[(String, f64)]) -> String {
    factors
        .iter()
        .map(|(c, f)| format!("{f:.2}{c}"))
        .collect::<Vec<_>>()
        .join("+")
}

/// Combinations of `cases` under `r`.
pub fn combinations(cases: &[LoadCase], r: &Rules) -> Vec<Combination> {
    let perm: Vec<&LoadCase> = cases
        .iter()
        .filter(|c| c.nature == LoadNature::Permanent)
        .collect();
    let var: Vec<&LoadCase> = cases
        .iter()
        .filter(|c| matches!(c.nature, LoadNature::Variable | LoadNature::Wind))
        .collect();
    let wind = |c: &LoadCase| c.nature == LoadNature::Wind;
    let mut out = Vec::new();
    let mut n = 0;
    let mut push = |f: Vec<(String, f64)>, out: &mut Vec<Combination>| {
        n += 1;
        out.push(Combination {
            name: format!("{}{n}: {}", r.uls, label(&f)),
            limit_state: LimitState::Uls,
            factors: f,
        });
    };
    if let Some(g) = r.dead_only {
        push(perm.iter().map(|c| (c.id.clone(), g)).collect(), &mut out);
    }
    let base: Vec<(String, f64)> = perm.iter().map(|c| (c.id.clone(), r.gamma_g)).collect();
    if var.is_empty() && r.dead_only.is_none() {
        push(base.clone(), &mut out);
    }
    for i in 0..var.len() {
        let mut f = base.clone();
        for (j, v) in var.iter().enumerate() {
            let k = if i == j {
                r.gamma_q
            } else {
                r.gamma_q * if wind(v) { r.psi0_wind } else { r.psi0 }
            };
            if k > 0.0 {
                f.push((v.id.clone(), k));
            }
        }
        push(f, &mut out);
    }
    let mut s: Vec<(String, f64)> = perm.iter().map(|c| (c.id.clone(), 1.0)).collect();
    for v in &var {
        let k = if wind(v) { r.psi2_wind } else { r.psi2 };
        if k > 0.0 {
            s.push((v.id.clone(), k));
        }
    }
    out.push(Combination {
        name: format!("{}: {}", r.sls, label(&s)),
        limit_state: LimitState::Sls,
        factors: s,
    });
    // characteristic service combinations: G + Q1 + Σ ψ0·Qj (EN 1990 6.14b)
    let base: Vec<(String, f64)> = perm.iter().map(|c| (c.id.clone(), 1.0)).collect();
    if var.is_empty() {
        out.push(Combination {
            name: format!("CHAR: {}", label(&base)),
            limit_state: LimitState::Characteristic,
            factors: base.clone(),
        });
    }
    for i in 0..var.len() {
        let mut f = base.clone();
        for (j, v) in var.iter().enumerate() {
            let k = if i == j {
                1.0
            } else if wind(v) {
                r.psi0_wind
            } else {
                r.psi0
            };
            if k > 0.0 {
                f.push((v.id.clone(), k));
            }
        }
        out.push(Combination {
            name: format!("CHAR{}: {}", i + 1, label(&f)),
            limit_state: LimitState::Characteristic,
            factors: f,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cases() -> Vec<LoadCase> {
        vec![
            LoadCase {
                id: "G".into(),
                nature: LoadNature::Permanent,
                description: String::new(),
            },
            LoadCase {
                id: "Q".into(),
                nature: LoadNature::Variable,
                description: String::new(),
            },
        ]
    }

    #[test]
    fn asce7_has_dead_only_and_lrfd() {
        let c = combinations(&cases(), &ASCE7_LRFD);
        let names: Vec<_> = c.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "LC1: 1.40G",
                "LC2: 1.20G+1.60Q",
                "SLS: 1.00G+1.00Q",
                "CHAR1: 1.00G+1.00Q"
            ]
        );
    }

    #[test]
    fn en1990_and_is875() {
        let e: Vec<_> = combinations(&cases(), &EN1990)
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(
            e,
            [
                "ULS1: 1.35G+1.50Q",
                "SLS-QP: 1.00G+0.30Q",
                "CHAR1: 1.00G+1.00Q"
            ]
        );
        let i: Vec<_> = combinations(&cases(), &IS875)
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(
            i,
            ["LC1: 1.50G+1.50Q", "SLS: 1.00G+1.00Q", "CHAR1: 1.00G+1.00Q"]
        );
    }
}
