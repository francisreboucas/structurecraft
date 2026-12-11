//! Partial-factor load combinations for regional rule sets other than ABNT NBR 8681
//! (which keeps its own module): ASCE 7 (LRFD), EN 1990 (expression 6.10) and IS 875 / IS 456.
//!
//! Simplified for the MVP like NBR 8681: one ultimate combination per leading variable action,
//! companions with ψ0, and one serviceability combination for deflections. Wind has its own
//! leading factor (`gamma_w`; ASCE 7 wind is strength-level, 1.0W). Every ultimate combination
//! led by wind also gets a twin with the permanent actions favourable (`gamma_g_fav`) and no
//! other variable action (taken as 0 when favourable), for uplift, overturning and tension:
//! ASCE 7 0.9D + 1.0W, EN 1990 1.0G + 1.5W, IS 875 0.9DL + 1.5WL. The twins follow the other
//! ultimate combinations in the same numbering. Rule sets live in [`Rules`] so a workspace can
//! declare which one it uses.

use core_bim::{Combination, LimitState, LoadCase, LoadNature};

/// Factors of a partial-factor combination rule.
#[derive(Debug, Clone, Copy)]
pub struct Rules {
    /// Prefix of ultimate combination names ("ULS", "LC").
    pub uls: &'static str,
    /// Name of the serviceability combination ("SLS-QP", "SLS").
    pub sls: &'static str,
    /// Factor of unfavourable permanent actions.
    pub gamma_g: f64,
    /// Factor of favourable permanent actions, used in the twin of each wind-led combination.
    pub gamma_g_fav: f64,
    /// Factor of a leading variable action other than wind.
    pub gamma_q: f64,
    /// Factor of leading wind; a wind companion takes `gamma_w · psi0_wind`.
    pub gamma_w: f64,
    /// Companion factor of variable actions other than wind in ultimate combinations
    /// (applied to `gamma_q`).
    pub psi0: f64,
    /// Companion factor of wind (applied to `gamma_w`).
    pub psi0_wind: f64,
    /// Factor of variable actions (live, wind) in the serviceability combination.
    pub psi2: f64,
    pub psi2_wind: f64,
    /// Extra ultimate combination with permanent actions alone (ASCE 7: 1.4D).
    pub dead_only: Option<f64>,
}

/// ASCE 7-22 LRFD (2.3.1): 1.4D (Eq. 2.3-1); 1.2D + 1.6L + 0.5 companions (Eq. 2.3-2/2.3-3,
/// wind companion 0.5W); 1.2D + 1.0W + companions (Eq. 2.3-4); 0.9D + 1.0W (Eq. 2.3-5);
/// serviceability D + L. Simplification: a live load companion of wind takes 1.6 · 0.5 = 0.8L
/// (Eq. 2.3-4 has 1.0L, and 0.5 for roof live, snow and rain, which are not told apart yet).
pub const ASCE7_LRFD: Rules = Rules {
    uls: "LC",
    sls: "SLS",
    gamma_g: 1.2,
    gamma_g_fav: 0.9,
    gamma_q: 1.6,
    gamma_w: 1.0,
    psi0: 0.5,
    psi0_wind: 0.5,
    psi2: 1.0,
    psi2_wind: 0.0,
    dead_only: Some(1.4),
};

/// EN 1990 expression 6.10 (buildings, Annex A1 recommended values): 1.35G + 1.5Q1 +
/// 1.5ψ0Qi (ψ0 = 0.7 imposed, 0.6 wind); favourable 1.0G + 1.5W (Table A1.2(B), γG,inf = 1.00);
/// quasi-permanent G + ψ2Q (ψ2 = 0.3, wind 0).
pub const EN1990: Rules = Rules {
    uls: "ULS",
    sls: "SLS-QP",
    gamma_g: 1.35,
    gamma_g_fav: 1.0,
    gamma_q: 1.5,
    gamma_w: 1.5,
    psi0: 0.7,
    psi0_wind: 0.6,
    psi2: 0.3,
    psi2_wind: 0.0,
    dead_only: None,
};

/// No standard (the `blank` environment): every partial factor and every combination factor
/// 1.0, so the combinations are sums of the characteristic loads.
pub const UNFACTORED: Rules = Rules {
    uls: "U",
    sls: "S",
    gamma_g: 1.0,
    gamma_g_fav: 1.0,
    gamma_q: 1.0,
    gamma_w: 1.0,
    psi0: 1.0,
    psi0_wind: 1.0,
    psi2: 1.0,
    psi2_wind: 1.0,
    dead_only: None,
};

/// IS 456 Table 18 / IS 875 (Part 5): 1.5(DL + LL), 1.5(DL + WL) with companions;
/// favourable 0.9DL + 1.5WL (IS 456 Table 18, IS 800 Table 4); serviceability DL + LL.
pub const IS875: Rules = Rules {
    uls: "LC",
    sls: "SLS",
    gamma_g: 1.5,
    gamma_g_fav: 0.9,
    gamma_q: 1.5,
    gamma_w: 1.5,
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
    let lead = |v: &LoadCase| if wind(v) { r.gamma_w } else { r.gamma_q };
    let mut twins = Vec::new();
    for i in 0..var.len() {
        let mut f = base.clone();
        for (j, v) in var.iter().enumerate() {
            let k = if i == j {
                lead(v)
            } else if wind(v) {
                r.gamma_w * r.psi0_wind
            } else {
                r.gamma_q * r.psi0
            };
            if k > 0.0 {
                f.push((v.id.clone(), k));
            }
        }
        // permanent actions favourable, other variable actions 0 (e.g. ASCE 7 Eq. 2.3-5)
        if wind(var[i]) {
            let mut t: Vec<(String, f64)> =
                perm.iter().map(|c| (c.id.clone(), r.gamma_g_fav)).collect();
            t.push((var[i].id.clone(), r.gamma_w));
            if t != f {
                twins.push(t);
            }
        }
        push(f, &mut out);
    }
    for t in twins {
        push(t, &mut out);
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
            LoadCase::new("G", LoadNature::Permanent, ""),
            LoadCase::new("Q", LoadNature::Variable, ""),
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

    fn with_wind() -> Vec<LoadCase> {
        let mut c = cases();
        c.push(LoadCase::new("W", LoadNature::Wind, ""));
        c
    }

    fn uls(r: &Rules) -> Vec<String> {
        combinations(&with_wind(), r)
            .into_iter()
            .filter(|c| c.limit_state == LimitState::Uls)
            .map(|c| c.name)
            .collect()
    }

    /// ASCE 7-22 2.3.1: wind is strength-level, 1.0W leading (Eq. 2.3-4) and 0.5W as a
    /// companion (Eq. 2.3-3); 0.9D + 1.0W (Eq. 2.3-5).
    #[test]
    fn asce7_strength_level_wind_and_favourable_dead() {
        assert_eq!(
            uls(&ASCE7_LRFD),
            [
                "LC1: 1.40G",
                "LC2: 1.20G+1.60Q+0.50W",
                "LC3: 1.20G+0.80Q+1.00W",
                "LC4: 0.90G+1.00W",
            ]
        );
    }

    /// EN 1990 6.10 with Table A1.2(B): γG,inf = 1.00 and wind companion 1.5 · 0.6 = 0.9.
    #[test]
    fn en1990_favourable_permanent_twin() {
        assert_eq!(
            uls(&EN1990),
            [
                "ULS1: 1.35G+1.50Q+0.90W",
                "ULS2: 1.35G+1.05Q+1.50W",
                "ULS3: 1.00G+1.50W",
            ]
        );
    }

    /// IS 456 Table 18 / IS 800 Table 4: 0.9DL + 1.5WL; wind companion 1.5 · 0.8 = 1.2.
    #[test]
    fn is875_favourable_permanent_twin() {
        assert_eq!(
            uls(&IS875),
            [
                "LC1: 1.50G+1.50Q+1.20W",
                "LC2: 1.50G+1.50Q+1.50W",
                "LC3: 0.90G+1.50W",
            ]
        );
    }

    /// Characteristic combinations keep the unfactored wind with ψ0 as a companion.
    #[test]
    fn characteristic_combinations_unchanged_by_wind_factors() {
        let c: Vec<_> = combinations(&with_wind(), &ASCE7_LRFD)
            .into_iter()
            .filter(|c| c.limit_state == LimitState::Characteristic)
            .map(|c| c.name)
            .collect();
        assert_eq!(c, ["CHAR1: 1.00G+1.00Q+0.50W", "CHAR2: 1.00G+0.50Q+1.00W"]);
    }

    /// Without gravity loads the twin of a lone wind case equals it and is not repeated.
    #[test]
    fn twin_identical_to_its_combination_is_skipped() {
        let w = vec![LoadCase::new("W", LoadNature::Wind, "")];
        let names: Vec<_> = combinations(&w, &EN1990)
            .into_iter()
            .filter(|c| c.limit_state == LimitState::Uls)
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["ULS1: 1.50W"]);
    }
}
