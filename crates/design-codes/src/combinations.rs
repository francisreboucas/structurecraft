//! Partial-factor load combinations for regional rule sets other than ABNT NBR 8681
//! (which keeps its own module): ASCE 7 (LRFD), EN 1990 (expression 6.10) and IS 875 / IS 456.
//!
//! Simplified for the MVP like NBR 8681: one ultimate combination per leading variable action,
//! companions with ψ0, and one serviceability combination for deflections. Wind has its own
//! leading factor (`gamma_w`; ASCE 7 wind is strength-level, 1.0W). Every ultimate combination
//! led by wind also gets a twin with the permanent actions favourable (`gamma_g_fav`) and no
//! other variable action (taken as 0 when favourable), for uplift, overturning and tension:
//! ASCE 7 0.9D + 1.0W, EN 1990 1.0G + 1.5W, IS 875 0.9DL + 1.5WL. The twins follow the other
//! ultimate combinations in the same numbering. The factors are data of the environments
//! (RFC 0014): [`Rules`], read from their `combinations.toml` by [`parse`].

use core_bim::{Combination, CombinationSettings, LimitState, LoadCase, LoadNature};
use serde::Deserialize;

/// Factors of a partial-factor combination rule, as an environment gives them
/// (`combinations.toml`, `[partial_factor]`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    /// Prefix of ultimate combination names ("ULS", "LC").
    pub uls: String,
    /// Name of the serviceability combination ("SLS-QP", "SLS").
    pub sls: String,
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
    #[serde(default)]
    pub dead_only: Option<f64>,
    /// i18n keys (`note.*`) every set of these combinations carries ("note.unfactored").
    #[serde(default)]
    pub notes: Vec<String>,
}

impl Rules {
    pub fn check(&self) -> Result<(), String> {
        let f = [
            self.gamma_g,
            self.gamma_g_fav,
            self.gamma_q,
            self.gamma_w,
            self.psi0,
            self.psi0_wind,
            self.psi2,
            self.psi2_wind,
            self.dead_only.unwrap_or(0.0),
        ];
        if f.iter().any(|v| !(v.is_finite() && *v >= 0.0)) {
            return Err("every factor must be a number ≥ 0".into());
        }
        if self.uls.trim().is_empty() || self.sls.trim().is_empty() {
            return Err("uls and sls name the combinations".into());
        }
        if self.notes.iter().any(|n| !n.starts_with("note.")) {
            return Err("notes are i18n keys `note.*`".into());
        }
        Ok(())
    }
}

/// The engines that build combinations, by the name an environment gives them (RFC 0014 §2).
/// The engine is code; the tables it reads are the environment's.
pub const ENGINES: &[&str] = &["nbr8681", "partial_factor"];

/// A combinations library (`kind = "combinations"`): the engine and its tables.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: u32,
    kind: String,
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    #[allow(dead_code)]
    source: String,
    #[serde(default)]
    #[allow(dead_code)]
    status: String,
    engine: String,
    #[serde(default)]
    nbr8681: Option<crate::nbr8681::Tables>,
    #[serde(default)]
    partial_factor: Option<Rules>,
}

/// The tables of one engine.
#[derive(Debug, Clone, PartialEq)]
pub enum Engine {
    Nbr8681(Box<crate::nbr8681::Tables>),
    PartialFactor(Rules),
}

/// A combination rule read from an environment: its engine with its tables.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub id: String,
    pub name: String,
    pub engine: Engine,
    /// The rule's own notes, leaked once (tables live as long as the process).
    notes: Vec<&'static str>,
}

impl Table {
    /// The engine's name (`nbr8681`, `partial_factor`).
    pub fn engine_name(&self) -> &'static str {
        match self.engine {
            Engine::Nbr8681(_) => "nbr8681",
            Engine::PartialFactor(_) => "partial_factor",
        }
    }

    /// The load combinations of `cases` under the project's settings (the NBR 8681 engine
    /// reads them; the partial-factor one has none).
    pub fn combine(&self, cases: &[LoadCase], s: &CombinationSettings) -> Vec<Combination> {
        match &self.engine {
            Engine::Nbr8681(t) => crate::nbr8681::combinations(cases, &s.nbr8681, t),
            Engine::PartialFactor(r) => combinations(cases, r),
        }
    }

    /// i18n keys (`note.*`) of the simplifications behind those combinations.
    pub fn notes(&self, cases: &[LoadCase], s: &CombinationSettings) -> Vec<&'static str> {
        let mut out = match &self.engine {
            Engine::Nbr8681(t) => crate::nbr8681::notes(cases, &s.nbr8681, t),
            Engine::PartialFactor(_) => vec![],
        };
        out.extend(self.notes.iter().copied());
        if winds_combined(cases) {
            out.push("note.wind_cases_together");
        }
        out
    }
}

/// Parses a combinations library, checking its tables.
pub fn parse(text: &str) -> Result<Table, String> {
    let f: File = toml::from_str(text).map_err(|e| e.to_string())?;
    if f.format != 2 || f.kind != "combinations" {
        return Err(format!(
            "'{}' is not a combinations library of format 2",
            f.id
        ));
    }
    let engine = match (f.engine.as_str(), f.nbr8681, f.partial_factor) {
        ("nbr8681", Some(t), None) => {
            t.check().map_err(|e| format!("[nbr8681] {e}"))?;
            Engine::Nbr8681(Box::new(t))
        }
        ("partial_factor", None, Some(r)) => {
            r.check().map_err(|e| format!("[partial_factor] {e}"))?;
            Engine::PartialFactor(r)
        }
        (e, _, _) if !ENGINES.contains(&e) => {
            return Err(format!(
                "unknown engine '{e}' (this build has {})",
                ENGINES.join(", ")
            ));
        }
        (e, _, _) => return Err(format!("engine '{e}' needs its table [{e}], and only it")),
    };
    let notes = match &engine {
        Engine::PartialFactor(r) => r
            .notes
            .iter()
            .map(|n| &*Box::leak(n.clone().into_boxed_str()))
            .collect(),
        Engine::Nbr8681(_) => vec![],
    };
    Ok(Table {
        id: f.id,
        name: f.name,
        engine,
        notes,
    })
}

/// The sets of variable cases that may act together: one case of each exclusive group
/// (RFC 0021) and every case without a group, in the order of `var`. With a leading case, its
/// group is taken by it. Without groups there is one set, `var` itself.
pub(crate) fn acting_together<'a>(
    var: &[&'a LoadCase],
    leader: Option<&LoadCase>,
) -> Vec<Vec<&'a LoadCase>> {
    let mut groups: Vec<(&str, Vec<&str>)> = vec![];
    for c in var {
        let Some(g) = c.exclusive_group.as_deref() else {
            continue;
        };
        match groups.iter_mut().find(|(k, _)| *k == g) {
            Some((_, ids)) => ids.push(&c.id),
            None => groups.push((g, vec![&c.id])),
        }
    }
    if let Some(l) = leader
        && let Some(g) = l.exclusive_group.as_deref()
        && let Some((_, ids)) = groups.iter_mut().find(|(k, _)| *k == g)
    {
        ids.retain(|id| *id == l.id);
    }
    let mut picks: Vec<Vec<&str>> = vec![vec![]];
    for (_, ids) in &groups {
        picks = picks
            .iter()
            .flat_map(|p| ids.iter().map(move |id| [p.as_slice(), &[*id]].concat()))
            .collect();
    }
    picks
        .into_iter()
        .map(|p| {
            var.iter()
                .copied()
                .filter(|c| c.exclusive_group.is_none() || p.contains(&c.id.as_str()))
                .collect()
        })
        .collect()
}

/// Adds `t` unless it is there already (sets that differ only in a case whose factor is 0).
pub(crate) fn add_new<T: PartialEq>(out: &mut Vec<T>, t: T) {
    if !out.contains(&t) {
        out.push(t);
    }
}

/// `name`, or `name1`, `name2`… when there are `of` > 1 of them.
pub(crate) fn numbered(name: &str, i: usize, of: usize) -> String {
    if of > 1 {
        format!("{name}{}", i + 1)
    } else {
        name.to_string()
    }
}

/// Whether two wind cases may act together: without an exclusive group, two directions do.
fn winds_combined(cases: &[LoadCase]) -> bool {
    let wind: Vec<&LoadCase> = cases
        .iter()
        .filter(|c| c.nature == LoadNature::Wind)
        .collect();
    wind.iter().enumerate().any(|(i, a)| {
        wind[i + 1..]
            .iter()
            .any(|b| a.exclusive_group.is_none() || a.exclusive_group != b.exclusive_group)
    })
}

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
    for v in &var {
        let mut sets = Vec::new();
        for acting in acting_together(&var, Some(v)) {
            let mut f = base.clone();
            for c in acting {
                let k = if c.id == v.id {
                    lead(c)
                } else if wind(c) {
                    r.gamma_w * r.psi0_wind
                } else {
                    r.gamma_q * r.psi0
                };
                if k > 0.0 {
                    f.push((c.id.clone(), k));
                }
            }
            add_new(&mut sets, f);
        }
        // permanent actions favourable, other variable actions 0 (e.g. ASCE 7 Eq. 2.3-5)
        if wind(v) {
            let mut t: Vec<(String, f64)> =
                perm.iter().map(|c| (c.id.clone(), r.gamma_g_fav)).collect();
            t.push((v.id.clone(), r.gamma_w));
            if !sets.contains(&t) {
                twins.push(t);
            }
        }
        for f in sets {
            push(f, &mut out);
        }
    }
    for t in twins {
        push(t, &mut out);
    }
    let mut service = Vec::new();
    for acting in acting_together(&var, None) {
        let mut s: Vec<(String, f64)> = perm.iter().map(|c| (c.id.clone(), 1.0)).collect();
        for v in acting {
            let k = if wind(v) { r.psi2_wind } else { r.psi2 };
            if k > 0.0 {
                s.push((v.id.clone(), k));
            }
        }
        add_new(&mut service, s);
    }
    let count = service.len();
    for (i, s) in service.into_iter().enumerate() {
        out.push(Combination {
            name: format!("{}: {}", numbered(&r.sls, i, count), label(&s)),
            limit_state: LimitState::Sls,
            factors: s,
        });
    }
    // characteristic service combinations: G + Q1 + Σ ψ0·Qj (EN 1990 6.14b)
    let base: Vec<(String, f64)> = perm.iter().map(|c| (c.id.clone(), 1.0)).collect();
    if var.is_empty() {
        out.push(Combination {
            name: format!("CHAR: {}", label(&base)),
            limit_state: LimitState::Characteristic,
            factors: base.clone(),
        });
    }
    let mut n = 0;
    for v in &var {
        let mut sets = Vec::new();
        for acting in acting_together(&var, Some(v)) {
            let mut f = base.clone();
            for c in acting {
                let k = if c.id == v.id {
                    1.0
                } else if wind(c) {
                    r.psi0_wind
                } else {
                    r.psi0
                };
                if k > 0.0 {
                    f.push((c.id.clone(), k));
                }
            }
            add_new(&mut sets, f);
        }
        for f in sets {
            n += 1;
            out.push(Combination {
                name: format!("CHAR{n}: {}", label(&f)),
                limit_state: LimitState::Characteristic,
                factors: f,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rules of a shipped environment's combinations library.
    fn shipped(text: &str) -> Rules {
        match parse(text).unwrap().engine {
            Engine::PartialFactor(r) => r,
            Engine::Nbr8681(_) => panic!("not a partial-factor table"),
        }
    }
    fn asce7() -> Rules {
        shipped(include_str!("../../../environments/usa/combinations.toml"))
    }
    fn en1990() -> Rules {
        shipped(include_str!(
            "../../../environments/europe/combinations.toml"
        ))
    }
    fn is875() -> Rules {
        shipped(include_str!(
            "../../../environments/india/combinations.toml"
        ))
    }

    fn cases() -> Vec<LoadCase> {
        vec![
            LoadCase::new("G", LoadNature::Permanent, ""),
            LoadCase::new("Q", LoadNature::Variable, ""),
        ]
    }

    #[test]
    fn asce7_has_dead_only_and_lrfd() {
        let c = combinations(&cases(), &asce7());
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
        let e: Vec<_> = combinations(&cases(), &en1990())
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
        let i: Vec<_> = combinations(&cases(), &is875())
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

    /// RFC 0021 by hand for EN 1990: two wind directions in a group never meet; the one that
    /// does not lead is left out, and each accompanies the live load in turn.
    #[test]
    fn exclusive_winds_never_meet() {
        let mut c = cases();
        for id in ["Wx", "Wy"] {
            let mut w = LoadCase::new(id, LoadNature::Wind, "");
            w.exclusive_group = Some("wind".into());
            c.push(w);
        }
        assert!(!winds_combined(&c));
        let names: Vec<_> = combinations(&c, &en1990())
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(
            names,
            [
                "ULS1: 1.35G+1.50Q+0.90Wx",
                "ULS2: 1.35G+1.50Q+0.90Wy",
                "ULS3: 1.35G+1.05Q+1.50Wx",
                "ULS4: 1.35G+1.05Q+1.50Wy",
                "ULS5: 1.00G+1.50Wx",
                "ULS6: 1.00G+1.50Wy",
                "SLS-QP: 1.00G+0.30Q",
                "CHAR1: 1.00G+1.00Q+0.60Wx",
                "CHAR2: 1.00G+1.00Q+0.60Wy",
                "CHAR3: 1.00G+0.70Q+1.00Wx",
                "CHAR4: 1.00G+0.70Q+1.00Wy",
            ]
        );
        c[3].exclusive_group = None;
        assert!(winds_combined(&c));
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
            uls(&asce7()),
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
            uls(&en1990()),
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
            uls(&is875()),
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
        let c: Vec<_> = combinations(&with_wind(), &asce7())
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
        let names: Vec<_> = combinations(&w, &en1990())
            .into_iter()
            .filter(|c| c.limit_state == LimitState::Uls)
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["ULS1: 1.50W"]);
    }
}
