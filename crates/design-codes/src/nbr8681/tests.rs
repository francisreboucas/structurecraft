//! Combination lists checked against values computed by hand from the NBR 8681 tables
//! (RFC 0007, "Examples" and §3), and the MVP generator kept as the reference for models
//! without categories.

use core_bim::{
    Approach, ExceptionalCompanions, LimitState, LoadCase, LoadCategory as Cat, LoadNature,
    Nbr8681Settings, SpecialCompanions, TwinRule,
};

use std::sync::OnceLock;

use core_bim::Combination;

use super::Tables;

/// The tables of the shipped Brazilian environment (RFC 0014: the numbers are data).
fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let text = include_str!("../../../../environments/brazil/combinations.toml");
        match crate::combinations::parse(text).unwrap().engine {
            crate::combinations::Engine::Nbr8681(t) => *t,
            crate::combinations::Engine::PartialFactor(_) => panic!("not the nbr8681 engine"),
        }
    })
}

fn combinations(cases: &[LoadCase], s: &Nbr8681Settings) -> Vec<Combination> {
    super::combinations(cases, s, tables())
}

fn normal_combinations(cases: &[LoadCase]) -> Vec<Combination> {
    super::normal_combinations(cases, tables())
}

fn notes(cases: &[LoadCase], s: &Nbr8681Settings) -> Vec<&'static str> {
    super::notes(cases, s, tables())
}

fn case(id: &str, nature: LoadNature) -> LoadCase {
    LoadCase::new(id, nature, "")
}

fn cat(id: &str, category: Cat) -> LoadCase {
    let mut c = LoadCase::new(id, category.nature(), "");
    c.category = Some(category);
    c
}

fn names(cases: &[LoadCase], s: &Nbr8681Settings) -> Vec<String> {
    combinations(cases, s).into_iter().map(|c| c.name).collect()
}

fn uls(cases: &[LoadCase], s: &Nbr8681Settings) -> Vec<String> {
    combinations(cases, s)
        .into_iter()
        .filter(|c| c.limit_state == LimitState::Uls)
        .map(|c| c.name)
        .collect()
}

fn separated() -> Nbr8681Settings {
    Nbr8681Settings {
        approach: Approach::Separated,
        ..Default::default()
    }
}

fn grouped() -> Nbr8681Settings {
    Nbr8681Settings {
        approach: Approach::Grouped,
        ..Default::default()
    }
}

/// The generator of the MVP (before RFC 0007), verbatim: γg = γq = 1.4, favourable γg = 1.0
/// in the twins of wind-led combinations, ψ0/ψ1/ψ2 = 0.7/0.4/0.3 (wind 0.6/0.3/0).
mod mvp {
    use core_bim::{Combination, LimitState, LoadCase, LoadNature};

    const GAMMA_G: f64 = 1.4;
    const GAMMA_G_FAV: f64 = 1.0;
    const GAMMA_Q: f64 = 1.4;

    fn psi0(n: LoadNature) -> f64 {
        match n {
            LoadNature::Wind => 0.6,
            _ => 0.7,
        }
    }
    fn psi1(n: LoadNature) -> f64 {
        match n {
            LoadNature::Wind => 0.3,
            _ => 0.4,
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

    fn base(perm: &[&LoadCase]) -> Vec<(String, f64)> {
        perm.iter().map(|c| (c.id.clone(), 1.0)).collect()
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
        let mut qp = base(&perm);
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
        if var.is_empty() {
            out.push(Combination {
                name: format!("ELS-FREQ: {}", label(&base(&perm))),
                limit_state: LimitState::Frequent,
                factors: base(&perm),
            });
        }
        for i in 0..var.len() {
            let mut f = base(&perm);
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
        if var.is_empty() {
            out.push(Combination {
                name: format!("ELS-RARA: {}", label(&base(&perm))),
                limit_state: LimitState::Characteristic,
                factors: base(&perm),
            });
        }
        for i in 0..var.len() {
            let mut f = base(&perm);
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
}

/// RFC 0007 Compatibility: without categories and with the default settings, the same
/// combinations as the MVP, names, order and factors included.
#[test]
fn uncategorized_models_keep_the_mvp_combinations() {
    use LoadNature::*;
    let sets: Vec<Vec<LoadCase>> = vec![
        vec![],
        vec![case("G", Permanent)],
        vec![case("G", Permanent), case("Q", Variable)],
        vec![case("Q", Variable)],
        vec![case("W", Wind)],
        vec![case("G", Permanent), case("Q", Variable), case("W1", Wind)],
        vec![
            case("G", Permanent),
            case("G2", Permanent),
            case("Q", Variable),
            case("Q2", Variable),
            case("W1", Wind),
            case("W2", Wind),
        ],
        vec![case("W1", Wind), case("G", Permanent), case("Q", Variable)],
    ];
    for cases in &sets {
        assert_eq!(
            normal_combinations(cases),
            mvp::normal_combinations(cases),
            "{cases:?}"
        );
        // the approach does not change uncategorized cases (but grouped wind takes Table 5)
        for s in [separated(), grouped()] {
            let wind_grouped = s.approach == Approach::Grouped
                && cases.iter().any(|c| c.nature == LoadNature::Wind);
            if !wind_grouped {
                assert_eq!(
                    combinations(cases, &s),
                    mvp::normal_combinations(cases),
                    "{cases:?} {s:?}"
                );
            }
        }
    }
}

/// Uncategorized cases (NBR 6118 Table 11.1): γg = 1.4 unfavourable, 1.0 favourable; γq = 1.4;
/// wind (NBR 8681 Table 4, separated) 1.4, ψ0 = 0.6.
#[test]
fn wind_led_combination_has_a_favourable_permanent_twin() {
    let cases = [
        case("G", LoadNature::Permanent),
        case("Q", LoadNature::Variable),
        case("W1", LoadNature::Wind),
    ];
    assert_eq!(
        names(&cases, &Nbr8681Settings::default()),
        [
            "ELU1: 1.40G+1.40Q+0.84W1",
            "ELU2: 1.40G+0.98Q+1.40W1",
            "ELU3: 1.00G+1.40W1",
            "ELS-QP: 1.00G+0.30Q",
            "ELS-FREQ1: 1.00G+0.40Q",
            "ELS-FREQ2: 1.00G+0.30Q+0.30W1",
            "ELS-RARA1: 1.00G+1.00Q+0.30W1",
            "ELS-RARA2: 1.00G+0.40Q+1.00W1",
        ]
    );
}

#[test]
fn no_twin_without_wind() {
    let cases = [
        case("G", LoadNature::Permanent),
        case("Q", LoadNature::Variable),
    ];
    assert_eq!(uls(&cases, &Nbr8681Settings::default()).len(), 1);
}

fn residential_building(q: Cat) -> Vec<LoadCase> {
    vec![
        cat("G1", Cat::SelfWeightCast),
        cat("G2", Cat::General),
        cat("Q", q),
        case("W", LoadNature::Wind),
    ]
}

/// RFC 0007 example "A residential concrete building", separated approach: Table 1 (cast in
/// place 1.35, general 1.50, favourable 1.0), Table 4 (general 1.5, wind 1.4), Table 6
/// (residential 0.5/0.4/0.3, wind 0.6/0.3/0).
#[test]
fn residential_building_separated() {
    assert_eq!(
        names(&residential_building(Cat::Residential), &separated()),
        [
            "ELU1: 1.35G1+1.50G2+1.50Q+0.84W",
            "ELU2: 1.35G1+1.50G2+0.75Q+1.40W",
            "ELU3: 1.00G1+1.00G2+1.40W",
            "ELS-QP: 1.00G1+1.00G2+0.30Q",
            "ELS-FREQ1: 1.00G1+1.00G2+0.40Q",
            "ELS-FREQ2: 1.00G1+1.00G2+0.30Q+0.30W",
            "ELS-RARA1: 1.00G1+1.00G2+1.00Q+0.30W",
            "ELS-RARA2: 1.00G1+1.00G2+0.40Q+1.00W",
        ]
    );
}

/// The same building as offices (commercial, Table 6: 0.7/0.6/0.4) changes only ψ.
#[test]
fn office_building_separated() {
    assert_eq!(
        names(&residential_building(Cat::Commercial), &separated()),
        [
            "ELU1: 1.35G1+1.50G2+1.50Q+0.84W",
            "ELU2: 1.35G1+1.50G2+1.05Q+1.40W",
            "ELU3: 1.00G1+1.00G2+1.40W",
            "ELS-QP: 1.00G1+1.00G2+0.40Q",
            "ELS-FREQ1: 1.00G1+1.00G2+0.60Q",
            "ELS-FREQ2: 1.00G1+1.00G2+0.40Q+0.30W",
            "ELS-RARA1: 1.00G1+1.00G2+1.00Q+0.30W",
            "ELS-RARA2: 1.00G1+1.00G2+0.60Q+1.00W",
        ]
    );
    // a parking floor (storage, 0.8/0.7/0.6)
    let c = names(&residential_building(Cat::Storage), &separated());
    assert_eq!(c[1], "ELU2: 1.35G1+1.50G2+1.20Q+1.40W");
    assert_eq!(c[3], "ELS-QP: 1.00G1+1.00G2+0.60Q");
    assert_eq!(c[4], "ELS-FREQ1: 1.00G1+1.00G2+0.70Q");
}

/// The residential building with grouped actions: one row in Tables 2 and 5 (2025 edition),
/// 1.35 for the permanent actions and 1.5 for the variable ones, wind included.
#[test]
fn residential_building_grouped() {
    let cases = residential_building(Cat::Residential);
    assert_eq!(
        uls(&cases, &grouped()),
        [
            "ELU1: 1.35G1+1.35G2+1.50Q+0.90W",
            "ELU2: 1.35G1+1.35G2+0.75Q+1.50W",
            "ELU3: 1.00G1+1.00G2+1.50W",
        ]
    );
}

/// Table 1 of the 2025 edition: equipment joins the steel row (1.25 / 1.15 / 1.10); timber
/// and industrialized elements join the precast row (1.30 / 1.20 / 1.15); industrialized
/// elements with in-situ additions 1.40 / 1.30 / 1.20; masonry and finishes 1.50 / 1.40 / 1.30.
#[test]
fn table_1_rows_of_the_2025_edition() {
    let cases = [
        cat("S", Cat::SelfWeightSteel),
        cat("E", Cat::Equipment),
        cat("P", Cat::SelfWeightPrecast),
        cat("T", Cat::SelfWeightTimber),
        cat("I", Cat::Industrialized),
        cat("J", Cat::IndustrializedInSitu),
        cat("C", Cat::SelfWeightCast),
        cat("M", Cat::General),
        cat("Q", Cat::Construction),
        case("A", LoadNature::Accidental),
    ];
    assert_eq!(
        uls(&cases, &separated()),
        [
            "ELU1: 1.25S+1.25E+1.30P+1.30T+1.30I+1.40J+1.35C+1.50M+1.50Q",
            "ELU-ESP2: 1.15S+1.15E+1.20P+1.20T+1.20I+1.30J+1.25C+1.40M+1.30Q",
            "ELU-EXC3: 1.10S+1.10E+1.15P+1.15T+1.15I+1.20J+1.15C+1.30M+1.00A+0.30Q",
        ]
    );
}

/// Silos and reservoirs (Table 6 note d): ψ0 = ψ1 = ψ2 = 1.0, γ of truncated actions (Table 4:
/// 1.2 / 1.1 / 1.0) when separated, Table 5 (1.5) when grouped.
#[test]
fn silos_and_reservoirs() {
    let cases = [
        cat("G", Cat::SelfWeightCast),
        cat("R", Cat::SiloReservoir),
        cat("Q", Cat::Residential),
    ];
    assert_eq!(
        names(&cases, &separated()),
        [
            "ELU1: 1.35G+1.20R+0.75Q",
            "ELU2: 1.35G+1.20R+1.50Q",
            "ELS-QP: 1.00G+1.00R+0.30Q",
            "ELS-FREQ1: 1.00G+1.00R+0.30Q",
            "ELS-FREQ2: 1.00G+1.00R+0.40Q",
            "ELS-RARA1: 1.00G+1.00R+0.40Q",
            "ELS-RARA2: 1.00G+1.00R+1.00Q",
        ]
    );
    assert_eq!(uls(&cases, &grouped())[0], "ELU1: 1.35G+1.50R+0.75Q");
    assert!(notes(&cases, &separated()).is_empty());
}

/// Railway bridges have one row in Table 6 of the 2025 edition: 1.0 / 1.0 / 0.6.
#[test]
fn railway_bridges() {
    let cases = [
        cat("G", Cat::SelfWeightCast),
        cat("L", Cat::RailBridge),
        case("W", LoadNature::Wind),
    ];
    let n = names(&cases, &separated());
    assert_eq!(n[1], "ELU2: 1.35G+1.50L+1.40W");
    assert_eq!(n[3], "ELS-QP: 1.00G+0.60L");
    assert_eq!(n[4], "ELS-FREQ1: 1.00G+1.00L");
}

/// RFC 0007 example "Cladding panels": a steel building with the panels in a case of their
/// own (`industrialized`, 1.30 / 1.0 in the 2025 edition), separated approach.
#[test]
fn cladding_panels_industrialized() {
    let cases = [
        cat("G", Cat::SelfWeightSteel),
        cat("GC", Cat::Industrialized),
        cat("Q", Cat::Commercial),
        case("W", LoadNature::Wind),
    ];
    assert_eq!(
        names(&cases, &separated()),
        [
            "ELU1: 1.25G+1.30GC+1.50Q+0.84W",
            "ELU2: 1.25G+1.30GC+1.05Q+1.40W",
            "ELU3: 1.00G+1.00GC+1.40W",
            "ELS-QP: 1.00G+1.00GC+0.40Q",
            "ELS-FREQ1: 1.00G+1.00GC+0.60Q",
            "ELS-FREQ2: 1.00G+1.00GC+0.40Q+0.30W",
            "ELS-RARA1: 1.00G+1.00GC+1.00Q+0.30W",
            "ELS-RARA2: 1.00G+1.00GC+0.60Q+1.00W",
        ]
    );
}

/// RFC 0007 example "Stairs and guardrails": their weight is `self_weight_steel` (1.25 / 1.0
/// normal, 1.15 special); every leading action gets a twin with `favourable_twins: all`.
#[test]
fn stairs_self_weight_steel() {
    let cases = [
        cat("G", Cat::SelfWeightCast),
        cat("GE", Cat::SelfWeightSteel),
        cat("Q", Cat::Residential),
    ];
    let s = Nbr8681Settings {
        approach: Approach::Separated,
        favourable_twins: TwinRule::All,
        special: true,
        ..Default::default()
    };
    assert_eq!(
        names(&cases, &s),
        [
            "ELU1: 1.35G+1.25GE+1.50Q",
            "ELU2: 1.00G+1.00GE+1.50Q",
            "ELU-ESP3: 1.25G+1.15GE+1.30Q",
            "ELU-ESP4: 1.00G+1.00GE+1.30Q",
            "ELS-QP: 1.00G+1.00GE+0.30Q",
            "ELS-FREQ1: 1.00G+1.00GE+0.40Q",
            "ELS-RARA1: 1.00G+1.00GE+1.00Q",
        ]
    );
}

/// Separated approach, Table 4: truncated and temperature 1.2, wind 1.4; Table 1 steel 1.25.
#[test]
fn separated_truncated_and_temperature() {
    let cases = [
        cat("G", Cat::SelfWeightSteel),
        cat("T", Cat::Temperature),
        cat("R", Cat::Truncated),
        case("W", LoadNature::Wind),
    ];
    // T ψ0 0.6 → 0.72; R ψ0 0.7 (no row in Table 6) → 0.84; W ψ0 0.6 → 0.84
    assert_eq!(
        uls(&cases, &separated()),
        [
            "ELU1: 1.25G+1.20T+0.84R+0.84W",
            "ELU2: 1.25G+0.72T+1.20R+0.84W",
            "ELU3: 1.25G+0.72T+0.84R+1.40W",
            "ELU4: 1.00G+1.40W",
        ]
    );
    // grouped: temperature keeps Table 4 (Table 5 note), the rest 1.5, G 1.35
    assert_eq!(uls(&cases, &grouped())[0], "ELU1: 1.35G+1.20T+1.05R+0.90W");
}

/// Indirect actions (Table 3): 1.2 unfavourable, 0 favourable and in exceptional
/// combinations; prestressing (Table 3, 2025 edition): 1.2 unfavourable, 0.9 favourable in
/// every combination type. Both keep Table 3 with grouped actions.
#[test]
fn indirect_actions_and_prestress_keep_table_3() {
    let cases = [
        cat("G", Cat::SelfWeightCast),
        cat("S", Cat::Indirect),
        cat("P", Cat::Prestress),
        case("W", LoadNature::Wind),
        case("A", LoadNature::Accidental),
    ];
    // cast in place 1.35 / 1.15 in both approaches; wind 1.4 separated, 1.5 grouped
    for (s, w) in [(separated(), "1.40"), (grouped(), "1.50")] {
        assert_eq!(
            uls(&cases, &s),
            [
                format!("ELU1: 1.35G+1.20S+1.20P+{w}W"),
                format!("ELU2: 1.00G+0.90P+{w}W"),
                "ELU-EXC3: 1.15G+1.20P+1.00A".to_string(),
            ]
        );
    }
}

/// An override replaces the table value in every combination type (RFC 0007 §3): water at
/// γ = 1.2 (NBR 6118 11.4.1.3) in normal, special and exceptional combinations.
#[test]
fn overrides_apply_to_every_combination_type() {
    let mut w = cat("H", Cat::Truncated);
    w.gamma = Some(1.2);
    let mut g = cat("G", Cat::SelfWeightCast);
    g.gamma_fav = Some(0.9);
    let cases = [g, w, case("A", LoadNature::Accidental)];
    let s = Nbr8681Settings {
        special: true,
        favourable_twins: TwinRule::All,
        ..Default::default()
    };
    assert_eq!(
        uls(&cases, &s),
        [
            "ELU1: 1.35G+1.20H*",
            "ELU2: 0.90G*+1.20H*",
            "ELU-ESP3: 1.25G+1.20H*",
            "ELU-ESP4: 0.90G*+1.20H*",
            "ELU-EXC5: 1.15G+1.00A+0.36H*",
        ]
    );
}

/// A `reverses_permanent` case (earth pressure) gets a twin like wind; overrides are marked.
#[test]
fn reversing_case_and_overrides() {
    let mut e = cat("E", Cat::Storage);
    e.reverses_permanent = true;
    let mut q = cat("Q", Cat::Residential);
    q.gamma = Some(1.6);
    q.psi2 = Some(0.5);
    let cases = [cat("G", Cat::SelfWeightPrecast), e, q];
    assert_eq!(
        names(&cases, &separated()),
        [
            "ELU1: 1.30G+1.50E+0.80Q*",
            "ELU2: 1.30G+1.20E+1.60Q*",
            "ELU3: 1.00G+1.50E",
            "ELS-QP: 1.00G+0.60E+0.50Q*",
            "ELS-FREQ1: 1.00G+0.70E+0.50Q*",
            "ELS-FREQ2: 1.00G+0.60E+0.40Q",
            "ELS-RARA1: 1.00G+1.00E+0.40Q",
            "ELS-RARA2: 1.00G+0.70E+1.00Q",
        ]
    );
}

/// ELU-EXC (5.1.3.3): γg of exceptional combinations (uncategorized: 1.2, NBR 6118 Table
/// 11.1), Fexc, and γq = 1.0 with ψ0,ef = ψ2 (default), ψ0, or 0.7·ψ2 when fire leads (Table 6
/// note). Numbered after the ELU combinations and their twins.
#[test]
fn exceptional_combinations() {
    let cases = [
        case("G", LoadNature::Permanent),
        cat("Q", Cat::Commercial),
        case("W", LoadNature::Wind),
        case("A", LoadNature::Accidental),
    ];
    let mut s = Nbr8681Settings::default();
    assert_eq!(
        uls(&cases, &s),
        [
            "ELU1: 1.40G+1.50Q+0.84W",
            "ELU2: 1.40G+1.05Q+1.40W",
            "ELU3: 1.00G+1.40W",
            "ELU-EXC4: 1.20G+1.00A+0.40Q",
        ]
    );
    s.exceptional_companions = ExceptionalCompanions::Psi0;
    assert_eq!(uls(&cases, &s)[3], "ELU-EXC4: 1.20G+1.00A+0.70Q+0.60W");
    s.exceptional_companions = ExceptionalCompanions::Fire;
    assert_eq!(uls(&cases, &s)[3], "ELU-EXC4: 1.20G+1.00A+0.28Q");
    // an uncategorized model only gains the ELU-EXC combinations
    let plain = [
        case("G", LoadNature::Permanent),
        case("Q", LoadNature::Variable),
        case("A", LoadNature::Accidental),
    ];
    let mut expected: Vec<String> = mvp::normal_combinations(&plain[..2])
        .into_iter()
        .map(|c| c.name)
        .collect();
    expected.insert(1, "ELU-EXC2: 1.20G+1.00A+0.30Q".into());
    assert_eq!(names(&plain, &Nbr8681Settings::default()), expected);
}

/// ELU-ESP (5.1.3.2) led by each construction case (separated: steel 1.15, general variable
/// 1.3, ψ0,ef = ψ0), after the ELU combinations.
#[test]
fn construction_cases_lead_special_combinations() {
    let cases = [
        cat("G", Cat::SelfWeightSteel),
        cat("Q", Cat::Residential),
        cat("C", Cat::Construction),
    ];
    assert_eq!(
        uls(&cases, &separated()),
        [
            "ELU1: 1.25G+1.50Q+1.05C",
            "ELU2: 1.25G+0.75Q+1.50C",
            "ELU-ESP3: 1.15G+0.65Q+1.30C",
        ]
    );
    // a construction action of very short duration: ψ0,ef = ψ2
    let s = Nbr8681Settings {
        special_companions: SpecialCompanions::Psi2,
        ..Default::default()
    };
    assert_eq!(uls(&cases, &s)[2], "ELU-ESP3: 1.15G+0.39Q+1.30C");
}

#[test]
fn notes_report_mvp_factors_and_untabulated_psi() {
    let s = Nbr8681Settings::default();
    let plain = [
        case("G", LoadNature::Permanent),
        case("Q", LoadNature::Variable),
    ];
    assert_eq!(notes(&plain, &s), ["note.nbr8681_uncategorized"]);
    assert!(notes(&residential_building(Cat::Residential), &s).is_empty());
    let cases = [cat("G", Cat::SelfWeightSteel), cat("R", Cat::Truncated)];
    assert_eq!(notes(&cases, &s), ["note.nbr8681_psi_not_tabulated"]);
    let special = Nbr8681Settings {
        special: true,
        ..Default::default()
    };
    assert_eq!(
        notes(&residential_building(Cat::Residential), &special),
        ["note.nbr8681_special_psi0"]
    );
    let chosen = Nbr8681Settings {
        special_companions: SpecialCompanions::Psi2,
        ..special
    };
    assert!(notes(&residential_building(Cat::Residential), &chosen).is_empty());
}

/// RFC 0021, the case of issue #74 by hand: with one wind at a time, no combination has both,
/// and each wind accompanies the live load in turn. Wind has ψ2 = 0, so the quasi-permanent
/// combination stays one.
#[test]
fn exclusive_cases_never_meet() {
    let wind = |id: &str| LoadCase {
        exclusive_group: Some("wind".into()),
        ..case(id, LoadNature::Wind)
    };
    let mut cases = vec![
        case("G", LoadNature::Permanent),
        case("Q", LoadNature::Variable),
        wind("W1"),
        wind("W2"),
    ];
    let s = Nbr8681Settings::default();
    assert_eq!(
        names(&cases, &s),
        [
            "ELU1: 1.40G+1.40Q+0.84W1",
            "ELU2: 1.40G+1.40Q+0.84W2",
            "ELU3: 1.40G+0.98Q+1.40W1",
            "ELU4: 1.40G+0.98Q+1.40W2",
            "ELU5: 1.00G+1.40W1",
            "ELU6: 1.00G+1.40W2",
            "ELS-QP: 1.00G+0.30Q",
            "ELS-FREQ1: 1.00G+0.40Q",
            "ELS-FREQ2: 1.00G+0.30Q+0.30W1",
            "ELS-FREQ3: 1.00G+0.30Q+0.30W2",
            "ELS-RARA1: 1.00G+1.00Q+0.30W1",
            "ELS-RARA2: 1.00G+1.00Q+0.30W2",
            "ELS-RARA3: 1.00G+0.40Q+1.00W1",
            "ELS-RARA4: 1.00G+0.40Q+1.00W2",
        ]
    );
    // a second group (a tank full or half full) multiplies the choices, and an accidental
    // action meets each state of the tank once
    for id in ["T1", "T2"] {
        let mut t = cat(id, Cat::SiloReservoir);
        t.exclusive_group = Some("tank".into());
        cases.push(t);
    }
    cases.push(case("A", LoadNature::Accidental));
    let all = combinations(&cases, &s);
    for c in &all {
        let has = |id: &str| c.factors.iter().any(|(k, _)| k == id);
        assert!(
            !(has("W1") && has("W2")) && !(has("T1") && has("T2")),
            "{}",
            c.name
        );
    }
    let count = |p: &str| all.iter().filter(|c| c.name.starts_with(p)).count();
    // led by Q: 2 × 2; by each wind: 2 tanks; by each tank: 2 winds; and a twin per wind
    assert_eq!(count("ELU") - count("ELU-EXC"), 4 + 4 + 4 + 2);
    assert_eq!((count("ELU-EXC"), count("ELS-QP")), (2, 2));
}
