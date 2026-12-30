//! The state of each mode in the fixed cases of RFC 0020, and the behaviour of the interface.

use cold_formed::Section;
use cold_formed::buckling::{
    Cache, Elastic, Error, Loading, Mode, NotApplicable, Source, Undetermined, analyse,
};
use std::sync::Arc;

const STEEL: Elastic = Elastic { e: 200e9, nu: 0.3 };

/// A lipped channel in millimetres, with the inner radius equal to the thickness.
fn lipped(h: f64, b: f64, d: f64, t: f64) -> Section {
    let [h, b, d, t] = [h, b, d, t].map(|x| x * 1e-3);
    Section::LippedChannel { h, b, d, t, r: t }
}

/// Inside the range of the shell reference (RFC 0020, 3.3) the value is used; outside it, whatever
/// the dimension that leaves the range, the mode stays undetermined.
#[test]
fn a_hidden_distortional_mode_is_never_lost() {
    let distortional = |section, elastic| {
        analyse(section, elastic, Loading::Compression)
            .unwrap()
            .buckling
            .distortional
    };
    let Mode::Computed {
        critical,
        half_wavelength,
        source: Source::ConstrainedLength,
    } = distortional(lipped(300.0, 85.0, 25.0, 2.0), STEEL)
    else {
        panic!("Ue 300x85x25x2.00 must have a distortional load");
    };
    // The shell reference (CalculiX, S8R elements): 106.2 kN at 1016 mm.
    assert!((critical / 106.2e3 - 1.0).abs() < 0.005);
    assert!((half_wavelength / 1.016 - 1.0).abs() < 0.01);

    let sharper = Section::LippedChannel {
        h: 0.300,
        b: 0.085,
        d: 0.025,
        t: 0.003,
        r: 0.002,
    };
    for (section, elastic) in [
        (lipped(300.0, 85.0, 25.0, 1.5), STEEL),
        (lipped(301.0, 85.0, 25.0, 2.0), STEEL),
        (lipped(300.0, 84.0, 25.0, 2.0), STEEL),
        (lipped(300.0, 101.0, 25.0, 2.0), STEEL),
        (lipped(300.0, 85.0, 24.0, 2.0), STEEL),
        (sharper, STEEL),
        (
            lipped(300.0, 85.0, 25.0, 2.0),
            Elastic { nu: 0.29, ..STEEL },
        ),
    ] {
        assert_eq!(
            distortional(section, elastic),
            Mode::Undetermined {
                reason: Undetermined::NotValidated
            },
            "{section:?}"
        );
    }
}

/// The 14 lipped channels of NBR 6355 without a distortional minimum in compression, against the
/// shell reference of RFC 0020, 3.3 (`tools/shell_reference`). The RFC accepts 5 %. The largest
/// difference is 0.2 %, and the test keeps it below 0.5 %.
#[test]
fn the_hidden_distortional_mode_agrees_with_the_shell_reference() {
    let mut sections = 0;
    for row in include_str!("data/shell.csv")
        .lines()
        .filter(|line| !line.starts_with(['#', 'h']))
    {
        let v: Vec<f64> = row.split(',').map(|x| x.parse().unwrap()).collect();
        let result = analyse(lipped(v[0], v[1], v[2], v[3]), STEEL, Loading::Compression).unwrap();
        let estimate = result.distortional_estimate.unwrap();
        assert!(
            (estimate.half_wavelength * 1e3 / v[4] - 1.0).abs() < 0.001,
            "{row}: {estimate:?}"
        );
        assert!(
            (estimate.critical / (v[6] * 1e3) - 1.0).abs() < 0.005,
            "{row}: {estimate:?}"
        );
        assert_eq!(
            result.buckling.distortional,
            Mode::Computed {
                critical: estimate.critical,
                half_wavelength: estimate.half_wavelength,
                source: Source::ConstrainedLength,
            },
            "{row}"
        );
        sections += 1;
    }
    assert_eq!(sections, 14);
}

#[test]
fn a_hidden_local_mode_is_never_lost() {
    let result = analyse(lipped(300.0, 85.0, 25.0, 6.3), STEEL, Loading::Compression).unwrap();
    let Mode::Computed {
        critical,
        source: Source::ConstrainedLength,
        ..
    } = result.buckling.local
    else {
        panic!("{:?}", result.buckling.local);
    };
    // The same shell reference: 1366 kN, 1.2 % lower. It includes the shear deformation.
    assert!((critical / 1366e3 - 1.0).abs() < 0.02);
}

#[test]
fn a_shallow_local_minimum_is_found() {
    let result = analyse(lipped(250.0, 85.0, 25.0, 6.3), STEEL, Loading::Compression).unwrap();
    let Mode::Computed {
        critical,
        half_wavelength,
        source: Source::Minimum,
    } = result.buckling.local
    else {
        panic!("{:?}", result.buckling.local);
    };
    // CUFSM: 1769.4 kN at 236.2 mm.
    assert!((critical / 1769.4e3 - 1.0).abs() < 1e-3);
    assert!((half_wavelength / 0.2362 - 1.0).abs() < 0.01);
}

#[test]
fn a_plain_channel_does_not_distort() {
    let section = Section::Channel {
        h: 0.150,
        b: 0.050,
        t: 0.003,
        r: 0.003,
    };
    for loading in Loading::ALL {
        let result = analyse(section, STEEL, loading).unwrap();
        assert_eq!(
            result.buckling.distortional,
            Mode::NotApplicable {
                reason: NotApplicable::PlainChannel
            },
            "{loading:?}"
        );
        assert!(matches!(result.buckling.local, Mode::Computed { .. }));
        assert_eq!(result.distortional_estimate, None);
    }
}

#[test]
fn lips_in_tension_do_not_distort() {
    let section = lipped(150.0, 60.0, 20.0, 2.0);
    let state = |loading| {
        analyse(section, STEEL, loading)
            .unwrap()
            .buckling
            .distortional
    };
    assert_eq!(
        state(Loading::MinorBendingWebCompressed),
        Mode::NotApplicable {
            reason: NotApplicable::LipsInTension
        }
    );
    assert!(matches!(
        state(Loading::MinorBendingLipsCompressed),
        Mode::Computed { .. }
    ));
}

/// Two exact properties of linear buckling: the critical loads are proportional to Young's
/// modulus, and a section twice as large has four times the load at twice the half-wavelength.
#[test]
fn critical_loads_scale_with_the_modulus_and_the_size() {
    let of = |section, elastic| match analyse(section, elastic, Loading::Compression)
        .unwrap()
        .buckling
        .distortional
    {
        Mode::Computed {
            critical,
            half_wavelength,
            ..
        } => (critical, half_wavelength),
        other => panic!("{other:?}"),
    };
    let base = of(lipped(150.0, 60.0, 20.0, 2.0), STEEL);
    let softer = of(
        lipped(150.0, 60.0, 20.0, 2.0),
        Elastic { e: 100e9, ..STEEL },
    );
    let larger = of(lipped(300.0, 120.0, 40.0, 4.0), STEEL);
    assert!((softer.0 / base.0 - 0.5).abs() < 1e-6);
    assert!((larger.0 / base.0 - 4.0).abs() < 1e-5);
    assert!((larger.1 / base.1 - 2.0).abs() < 1e-5);
}

#[test]
fn impossible_sections_are_refused() {
    let refused = |section| {
        matches!(
            analyse(section, STEEL, Loading::Compression),
            Err(Error::Section(_))
        )
    };
    assert!(refused(lipped(150.0, 60.0, 20.0, 0.0)));
    assert!(refused(lipped(150.0, 60.0, 3.0, 2.0)));
    assert!(refused(lipped(150.0, 7.0, 20.0, 2.0)));
    assert!(refused(lipped(40.0, 60.0, 20.0, 2.0)));
    assert!(refused(lipped(f64::NAN, 60.0, 20.0, 2.0)));
    let nothing = Elastic { e: 0.0, nu: 0.3 };
    assert!(matches!(
        analyse(
            lipped(150.0, 60.0, 20.0, 2.0),
            nothing,
            Loading::Compression
        ),
        Err(Error::Elastic(_))
    ));
}

#[test]
fn the_cache_analyses_each_case_once() {
    let cache = Cache::default();
    let section = lipped(150.0, 60.0, 20.0, 2.0);
    let first = cache.analyse(section, STEEL, Loading::Compression).unwrap();
    let again = cache.analyse(section, STEEL, Loading::Compression).unwrap();
    assert!(Arc::ptr_eq(&first, &again));
    let other = cache
        .analyse(section, STEEL, Loading::MajorBending)
        .unwrap();
    assert!(!Arc::ptr_eq(&first, &other));
}
