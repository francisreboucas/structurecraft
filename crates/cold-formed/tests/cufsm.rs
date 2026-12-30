//! The adapter against the original CUFSM (RFC 0020, section 8).
//!
//! Source of `data/cufsm.csv`: CUFSM, <https://github.com/thinwalled/cufsm-git>, commit ab449ce,
//! run in GNU Octave with the mesh of this crate, E = 200 GPa, ν = 0.3 and inner radius = t.
//! None of its values comes from `cufsm-rs`. `min` rows are the minima of the signature curve
//! with their cFSM participation; `pureD` is the minimum of the distortional curve alone, and
//! `method` the signature curve at that half-wavelength.

use cold_formed::Section;
use cold_formed::buckling::{
    Elastic, Loading, Mode, ModeKind, NotApplicable, Source, Undetermined, analyse,
};
use std::collections::BTreeMap;

const STEEL: Elastic = Elastic { e: 200e9, nu: 0.3 };

#[derive(Debug, Default)]
struct Reference {
    /// Half-wavelength (m), critical load (N or N·m), distortional and local shares.
    minima: Vec<(f64, f64, f64, f64)>,
    /// Critical load at the half-wavelength of the distortional mode alone.
    method: Option<f64>,
}

type Case = ([String; 4], String);

fn references() -> BTreeMap<Case, Reference> {
    let mut out: BTreeMap<Case, Reference> = BTreeMap::new();
    for line in include_str!("data/cufsm.csv").lines().skip(1) {
        let f: Vec<&str> = line.split(',').collect();
        let case = ([f[0], f[1], f[2], f[3]].map(String::from), f[5].to_string());
        let entry = out.entry(case).or_default();
        let number = |i: usize| f[i].parse::<f64>().expect(line);
        if f[6].starts_with("min") {
            entry.minima.push((
                number(7) * 1e-3,
                number(8) * 1e3,
                number(10) / 100.0,
                number(11) / 100.0,
            ));
        } else if f[6] == "method" {
            entry.method = Some(number(8) * 1e3);
        }
    }
    out
}

fn section(dimensions: &[String; 4]) -> Section {
    let [h, b, d, t] = [0, 1, 2, 3].map(|i| dimensions[i].parse::<f64>().unwrap() * 1e-3);
    if d > 0.0 {
        Section::LippedChannel { h, b, d, t, r: t }
    } else {
        Section::Channel { h, b, t, r: t }
    }
}

fn loading(name: &str) -> Loading {
    match name {
        "N" => Loading::Compression,
        "Mx" => Loading::MajorBending,
        "MyWeb" => Loading::MinorBendingWebCompressed,
        "MyLip" => Loading::MinorBendingLipsCompressed,
        other => panic!("unknown loading {other}"),
    }
}

fn close(what: &str, got: f64, expected: f64, tolerance: f64) -> Option<String> {
    let error = got / expected - 1.0;
    (error.abs() > tolerance).then(|| {
        format!(
            "{what}: {got:.6e}, expected {expected:.6e} ({:+.3} %)",
            100.0 * error
        )
    })
}

/// The states and values that the reference gives for a case, compared with ours.
fn compare(case: &Case, reference: &Reference) -> Vec<String> {
    let (dimensions, name) = case;
    let plain = dimensions[2] == "0";
    let result = analyse(section(dimensions), STEEL, loading(name)).unwrap();
    let mut wrong = vec![];

    let expected = |kind| {
        reference
            .minima
            .iter()
            .filter(|(_, _, d, l)| (d > l) == (kind == ModeKind::Distortional))
            .map(|m| m.1)
            .min_by(f64::total_cmp)
    };
    match (result.buckling.local, expected(ModeKind::Local)) {
        (
            Mode::Computed {
                critical,
                source: Source::Minimum,
                ..
            },
            Some(e),
        ) => wrong.extend(close("local", critical, e, 1e-3)),
        (
            Mode::Computed {
                source: Source::ConstrainedLength,
                ..
            },
            None,
        ) => {}
        (got, e) => wrong.push(format!("local: {got:?}, expected {e:?}")),
    }
    match (
        result.buckling.distortional,
        expected(ModeKind::Distortional),
    ) {
        (
            Mode::Computed {
                critical,
                source: Source::Minimum,
                ..
            },
            Some(e),
        ) => wrong.extend(close("distortional", critical, e, 1e-3)),
        (
            Mode::NotApplicable {
                reason: NotApplicable::PlainChannel,
            },
            None,
        ) if plain => {}
        (
            Mode::NotApplicable {
                reason: NotApplicable::LipsInTension,
            },
            None,
        ) if !plain && name == "MyWeb" => {}
        // Inside or outside the range of the shell reference, the value is the one of CUFSM.
        (
            Mode::Undetermined {
                reason: Undetermined::NotValidated,
            }
            | Mode::Computed {
                source: Source::ConstrainedLength,
                ..
            },
            None,
        ) if !plain && name == "N" => {
            let estimate = result.distortional_estimate.unwrap().critical;
            wrong.extend(close("estimate", estimate, reference.method.unwrap(), 1e-3));
        }
        (got, e) => wrong.push(format!("distortional: {got:?}, expected {e:?}")),
    }
    wrong
        .into_iter()
        .map(|w| format!("{} {name}: {w}", dimensions.join("x")))
        .collect()
}

fn check(references: &[(&Case, &Reference)]) {
    let wrong: Vec<String> = references.iter().flat_map(|(c, r)| compare(c, r)).collect();
    assert!(
        wrong.is_empty(),
        "{} differences:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// One case in thirteen, which goes through the four loadings: the suite stays quick.
#[test]
fn agrees_with_cufsm() {
    let references = references();
    check(&references.iter().step_by(13).collect::<Vec<_>>());
}

/// The whole table. Run it when the version of `cufsm-rs` or the mesh changes:
/// `cargo test -p cold-formed -- --ignored`.
#[test]
#[ignore = "takes minutes"]
fn agrees_with_cufsm_in_every_case() {
    let references = references();
    assert_eq!(references.len(), 480);
    check(&references.iter().collect::<Vec<_>>());
}
