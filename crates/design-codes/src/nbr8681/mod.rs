//! Load combinations per ABNT NBR 8681:2025 (RFC 0007).
//!
//! Each load case takes the row of the tables its category selects (see [`tables`]), and the
//! project settings choose between actions considered separately and grouped, when
//! favourable twins are made, whether special combinations exist and the ψ0,ef of the
//! companion actions of special and exceptional ones. Combinations generated, in this order:
//!
//! - ELU (normal, 5.1.3.1): γg·ΣG + γq·Q1 + Σ γq·ψ0j·Qj, every variable action leading in turn.
//!   When the leading action can reverse the effect of the permanent ones (wind, or a case
//!   marked `reverses_permanent`), or for every leading action with `favourable_twins: all`,
//!   the combination gets a twin with the permanent actions favourable (Tables 1 and 2: 1.0;
//!   Table 3: 0 for indirect actions, 0.9 for prestressing) and the leading action alone:
//!   1.0·ΣG + γq·Q1, for uplift, overturning and tension. The twins follow the other ELU
//!   combinations in the numbering.
//! - ELU-ESP (special or construction, 5.1.3.2): the same with the factors of the special
//!   combinations and ψ0,ef = ψ0, or ψ2 when the leading action lasts a very short time
//!   (`special_companions`), led in turn by each `construction` case, or by every variable
//!   action when the `special` setting is on.
//! - ELU-EXC (exceptional, 5.1.3.3): γg·ΣG + Fexc + Σ γq·ψ0j,ef·Qj for each accidental case,
//!   with ψ0,ef = ψ2 (a very short exceptional action: explosion, impact; the default), ψ0, or
//!   0.7·ψ2 when fire leads (Table 6 note) (`exceptional_companions`).
//! - ELS-QP (quasi-permanent, 5.1.5.2): ΣG + Σ ψ2j·Qj.
//! - ELS-FREQ (frequent, 5.1.5.3): ΣG + ψ1·Q1 + Σ ψ2j·Qj, every variable action leading.
//! - ELS-RARA (rare, 5.1.5.4): ΣG + Q1 + Σ ψ1j·Qj, every variable action leading.
//!
//! Cases with the same `exclusive_group` never act together (RFC 0021): where a combination
//! above has every other variable action, there is one per choice of a case from each group,
//! the leading action taking its own group.
//!
//! The ultimate combinations share one numbering (ELU1, ELU2, …, then ELU-ESPn, ELU-EXCn), so
//! the ELU combinations keep their numbers whatever else the model has. A factor that comes
//! from a per-case override is marked in the name (`1.60Q*`); a factor of 0 is left out.
//! Cases without a category keep the MVP factors (NBR 6118 Table 11.1: γ = 1.4; ψ0/ψ1/ψ2 =
//! 0.7/0.4/0.3), so a model without categories and with the default settings gets the
//! combinations it always had, plus the ELU-EXC of its accidental cases; [`notes`] reports it.

pub mod tables;

#[cfg(test)]
mod tests;

use core_bim::{
    Combination, ExceptionalCompanions, LimitState, LoadCase, LoadCategory, LoadNature,
    Nbr8681Settings, SpecialCompanions, TwinRule,
};

use crate::combinations::{acting_together, add_new, numbered};
pub use tables::Tables;
use tables::{Kind, gamma_g, gamma_g_fav, gamma_q, psi};

/// A term of a combination: case, factor, whether the factor comes from an override.
#[derive(Debug, Clone, PartialEq)]
struct Term {
    case: String,
    k: f64,
    overridden: bool,
}

type Terms = Vec<Term>;

fn push(t: &mut Terms, c: &LoadCase, (k, overridden): (f64, bool)) {
    if k != 0.0 {
        t.push(Term {
            case: c.id.clone(),
            k,
            overridden,
        });
    }
}

fn label(t: &Terms) -> String {
    t.iter()
        .map(|t| {
            format!(
                "{:.2}{}{}",
                t.k,
                t.case,
                if t.overridden { "*" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join("+")
}

fn combination(name: String, limit_state: LimitState, t: Terms) -> Combination {
    let name = format!("{name}: {}", label(&t));
    Combination {
        name,
        limit_state,
        factors: t.into_iter().map(|t| (t.case, t.k)).collect(),
    }
}

/// Combinations of `cases` under the default settings (actions considered separately).
pub fn normal_combinations(cases: &[LoadCase], tb: &Tables) -> Vec<Combination> {
    combinations(cases, &Nbr8681Settings::default(), tb)
}

/// Every NBR 8681 combination of `cases` under the project settings `s`, with the
/// environment's tables `tb`.
pub fn combinations(cases: &[LoadCase], s: &Nbr8681Settings, tb: &Tables) -> Vec<Combination> {
    let perm: Vec<&LoadCase> = cases
        .iter()
        .filter(|c| c.nature == LoadNature::Permanent)
        .collect();
    let var: Vec<&LoadCase> = cases
        .iter()
        .filter(|c| matches!(c.nature, LoadNature::Variable | LoadNature::Wind))
        .collect();
    let acc: Vec<&LoadCase> = cases
        .iter()
        .filter(|c| c.nature == LoadNature::Accidental)
        .collect();

    let mut uls: Vec<(&str, Terms)> = Vec::new();
    ultimate(&perm, &var, &var, Kind::Normal, s, tb, "ELU", &mut uls);
    let construction: Vec<&LoadCase> = var
        .iter()
        .copied()
        .filter(|c| c.category == Some(LoadCategory::Construction))
        .collect();
    if s.special || !construction.is_empty() {
        let leaders = if s.special { &var } else { &construction };
        ultimate(
            &perm,
            &var,
            leaders,
            Kind::Special,
            s,
            tb,
            "ELU-ESP",
            &mut uls,
        );
    }
    for a in &acc {
        let mut sets = Vec::new();
        for acting in acting_together(&var, None) {
            let mut t = Terms::new();
            for p in &perm {
                push(&mut t, p, gamma_g(tb, p, Kind::Exceptional, s));
            }
            push(&mut t, a, (1.0, false));
            for v in acting {
                let (g, go) = gamma_q(tb, v, Kind::Exceptional, s);
                let (p, po) = match s.exceptional_companions {
                    ExceptionalCompanions::Psi2 => psi(tb, v, 2),
                    ExceptionalCompanions::Psi0 => psi(tb, v, 0),
                    ExceptionalCompanions::Fire => {
                        let (p2, po) = psi(tb, v, 2);
                        (0.7 * p2, po)
                    }
                };
                push(&mut t, v, (g * p, go || po));
            }
            add_new(&mut sets, t);
        }
        uls.extend(sets.into_iter().map(|t| ("ELU-EXC", t)));
    }
    let mut out: Vec<Combination> = uls
        .into_iter()
        .enumerate()
        .map(|(i, (prefix, t))| combination(format!("{prefix}{}", i + 1), LimitState::Uls, t))
        .collect();

    let base = || {
        let mut t = Terms::new();
        for p in &perm {
            push(&mut t, p, (1.0, false));
        }
        t
    };
    // quasi-permanent combination (5.1.5.1): ΣG + Σ ψ2·Qj
    let mut qp = Vec::new();
    for acting in acting_together(&var, None) {
        let mut t = base();
        for v in acting {
            push(&mut t, v, psi(tb, v, 2));
        }
        add_new(&mut qp, t);
    }
    let count = qp.len();
    for (i, t) in qp.into_iter().enumerate() {
        out.push(combination(
            numbered("ELS-QP", i, count),
            LimitState::Sls,
            t,
        ));
    }
    // a service combination per leading action and set of companions
    let led = |lead: &dyn Fn(&LoadCase) -> (f64, bool), companion: usize| {
        let mut all = Vec::new();
        for l in &var {
            let mut sets = Vec::new();
            for acting in acting_together(&var, Some(l)) {
                let mut t = base();
                for v in acting {
                    let k = if v.id == l.id {
                        lead(v)
                    } else {
                        psi(tb, v, companion)
                    };
                    push(&mut t, v, k);
                }
                add_new(&mut sets, t);
            }
            all.extend(sets);
        }
        all
    };
    // frequent combinations (5.1.5.2): ΣG + ψ1·Q1 + Σ ψ2·Qj
    if var.is_empty() {
        out.push(combination("ELS-FREQ".into(), LimitState::Frequent, base()));
    }
    for (i, t) in led(&|v| psi(tb, v, 1), 2).into_iter().enumerate() {
        out.push(combination(
            format!("ELS-FREQ{}", i + 1),
            LimitState::Frequent,
            t,
        ));
    }
    // rare combinations (5.1.5.3): ΣG + Q1 + Σ ψ1·Qj
    if var.is_empty() {
        out.push(combination(
            "ELS-RARA".into(),
            LimitState::Characteristic,
            base(),
        ));
    }
    for (i, t) in led(&|_| (1.0, false), 1).into_iter().enumerate() {
        out.push(combination(
            format!("ELS-RARA{}", i + 1),
            LimitState::Characteristic,
            t,
        ));
    }
    out
}

/// Ultimate combinations of one type (normal or special): each of `leaders` leading in turn
/// with the other variable actions as companions (γq·ψ0), then the favourable twins. Without
/// a leading action, one combination of the permanent actions.
#[allow(clippy::too_many_arguments)]
fn ultimate<'a>(
    perm: &[&LoadCase],
    var: &[&LoadCase],
    leaders: &[&LoadCase],
    k: Kind,
    s: &Nbr8681Settings,
    tb: &Tables,
    prefix: &'a str,
    out: &mut Vec<(&'a str, Terms)>,
) {
    let mut base = Terms::new();
    for p in perm {
        push(&mut base, p, gamma_g(tb, p, k, s));
    }
    if leaders.is_empty() {
        out.push((prefix, base));
        return;
    }
    let mut twins = Vec::new();
    for leader in leaders {
        let mut sets = Vec::new();
        for acting in acting_together(var, Some(leader)) {
            let mut t = base.clone();
            for v in acting {
                if v.id == leader.id {
                    push(&mut t, v, gamma_q(tb, v, k, s));
                } else {
                    let (g, go) = gamma_q(tb, v, k, s);
                    let (p0, po) = psi(tb, v, companion_psi(k, s));
                    push(&mut t, v, (g * p0, go || po));
                }
            }
            add_new(&mut sets, t);
        }
        let reverses = leader.nature == LoadNature::Wind || leader.reverses_permanent;
        if reverses || s.favourable_twins == TwinRule::All {
            // permanent actions favourable, the other variable actions 0
            let mut twin = Terms::new();
            for p in perm {
                push(&mut twin, p, gamma_g_fav(tb, p, k));
            }
            push(&mut twin, leader, gamma_q(tb, leader, k, s));
            if !sets.contains(&twin) {
                twins.push(twin);
            }
        }
        out.extend(sets.into_iter().map(|t| (prefix, t)));
    }
    out.extend(twins.into_iter().map(|t| (prefix, t)));
}

/// Index of the ψ of the companion actions (ψ0,ef): ψ0 in normal combinations, ψ0 or ψ2 in
/// special ones as the settings say (5.1.3.2).
fn companion_psi(k: Kind, s: &Nbr8681Settings) -> usize {
    match (k, s.special_companions) {
        (Kind::Special, SpecialCompanions::Psi2) => 2,
        _ => 0,
    }
}

/// i18n keys (`note.*`) of the simplifications behind the combinations of `cases` under `s`.
pub fn notes(cases: &[LoadCase], s: &Nbr8681Settings, tb: &Tables) -> Vec<&'static str> {
    let mut out = Vec::new();
    if cases.iter().any(tables::uses_mvp_factors) {
        out.push("note.nbr8681_uncategorized");
    }
    if cases.iter().any(|c| tables::psi_not_tabulated(tb, c)) {
        out.push("note.nbr8681_psi_not_tabulated");
    }
    let special = s.special
        || cases
            .iter()
            .any(|c| c.category == Some(LoadCategory::Construction));
    if special && s.special_companions == SpecialCompanions::Psi0 {
        out.push("note.nbr8681_special_psi0");
    }
    out
}
