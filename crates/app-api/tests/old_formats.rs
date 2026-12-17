//! Projects written by earlier versions still open, with the same internal forces. The fixtures
//! in `fixtures/formats` are kept as they were written: never save them again with a newer
//! build. The forces are those of an independent plane-frame calculation (direct stiffness,
//! Euler-Bernoulli), not of this program: a C30 portal of 6 x 3 m with fixed bases, 20x40
//! columns and a 20x50 beam under its weight, 20 kN/m and, from T02 on, 10 kN of wind.

use std::path::{Path, PathBuf};

use app_api::Session;

/// Member, combination, |N| and |V| in kN.
type Force = (&'static str, &'static str, f64, f64);

const T01: &[Force] = &[
    ("P1", "ELU1", 102.90, 15.96),
    ("P2", "ELU1", 102.90, 15.96),
    ("V1", "ELU1", 15.96, 94.50),
];

const T02: &[Force] = &[
    ("P1", "ELU1", 101.11, 27.30),
    ("P2", "ELU1", 104.69, 35.70),
    ("V1", "ELU1", 35.70, 96.29),
    ("P1", "ELU2", 74.71, 16.07),
    ("P2", "ELU2", 80.69, 30.07),
    ("V1", "ELU2", 30.07, 72.29),
    ("P1", "ELU3", 10.51, 4.55),
    ("P2", "ELU3", 16.49, 9.45),
    ("V1", "ELU3", 9.45, 10.49),
];

const T05: &[Force] = &[
    ("P1", "ELU1", 112.96, 29.24),
    ("P2", "ELU1", 106.84, 37.64),
    ("V1", "ELU1", 37.64, 104.56),
    ("V1b", "ELU1", 37.64, 98.44),
    ("P1", "ELU2", 83.01, 17.43),
    ("P2", "ELU2", 82.19, 31.43),
    ("V1", "ELU2", 31.43, 74.61),
    ("V1b", "ELU2", 31.43, 73.79),
    ("P1", "ELU3", 10.51, 4.55),
    ("P2", "ELU3", 16.49, 9.45),
    ("V1", "ELU3", 9.45, 4.51),
    ("V1b", "ELU3", 9.45, 10.49),
];

fn fixture(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats")
        .join(file)
}

fn assert_forces(s: &mut Session, file: &str, forces: &[Force]) {
    let results = s.analyze().clone();
    for (name, comb, n, v) in forces {
        let id = s.model().resolve(name).unwrap();
        let r = results
            .for_element(id)
            .find(|r| r.combination.starts_with(comb))
            .unwrap_or_else(|| panic!("{file}: {name} has no {comb}"));
        // the references are rounded to 0.01 kN
        for (what, got, want) in [("N", r.n.abs(), n), ("V", r.shear(), v)] {
            assert!(
                (got / 1e3 - want).abs() < 0.0051,
                "{file}: {name} {comb} {what} = {} kN, not {want}",
                got / 1e3
            );
        }
    }
}

/// Opens a fixture, checks its version, revision and forces, then saves a copy in today's
/// format and checks that it reads back the same.
fn check(file: &str, version: u32, revision: u64, forces: &[Force]) {
    let path = fixture(file);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains(&format!("format_version: {version},")),
        "{file} was rewritten: it must stay in format {version}"
    );
    let mut s = Session::open(&path).unwrap_or_else(|e| panic!("{file}: {e}"));
    assert_eq!(s.model().revision, revision, "{file}");
    assert!(s.validate().is_empty(), "{file}: {:?}", s.validate());
    assert_forces(&mut s, file, forces);

    // One folder per fixture: tests run in parallel, and a shared folder could be removed
    // by one test between another's create_dir_all and save_as.
    let dir = std::env::temp_dir().join(format!(
        "stcad-old-formats-{}-{}",
        std::process::id(),
        file.trim_end_matches(".stcad")
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let copy = s.save_as(&dir.join(file), true).unwrap();
    let mut again = Session::open(&copy).unwrap();
    assert_eq!(again.model().revision, revision, "{file}");
    assert_forces(&mut again, file, forces);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn format_7_portal_opens() {
    check("v7-T01-portal.stcad", 7, 1, T01);
}

#[test]
fn format_7_portal_with_wind_opens() {
    check("v7-T02-portal-wind.stcad", 7, 1, T02);
}

/// T02 with the reinforcement designed by the version that wrote it.
#[test]
fn format_7_designed_portal_opens() {
    check("v7-T03-portal-designed.stcad", 7, 2, T02);
}

#[test]
fn format_8_split_beam_opens() {
    check("v8-T05-split-beam-point-load.stcad", 8, 4, T05);
}

/// T05 with a free grid line, from before the annotations (RFC 0016): it opens without any,
/// every view at 1:50.
#[test]
fn format_19_without_annotations_opens() {
    let file = "v19-T05-free-grid-line.stcad";
    check(file, 19, 5, T05);
    let s = Session::open(&fixture(file)).unwrap();
    let m = s.model();
    assert!(m.annotations.is_empty() && m.view_settings.is_empty());
    let level = *m.levels.keys().next().unwrap();
    assert_eq!(m.view_scale(app_api::core_bim::ViewRef::Plan(level)), 50);
}

/// T05 with a dimension in a plan at 1:100, from before the sheets (RFC 0017).
#[test]
fn format_20_without_sheets_opens() {
    let file = "v20-T05-annotations.stcad";
    check(file, 20, 6, T05);
    let s = Session::open(&fixture(file)).unwrap();
    let m = s.model();
    assert!(m.sheets.is_empty() && m.title_blocks.is_empty());
    assert!(m.images.is_empty() && m.variables.is_empty());
}

/// The DXF files of a view and of a detail are those the last build before the common drawing
/// form (RFC 0017 §5) wrote.
#[test]
fn the_dxf_files_have_not_changed() {
    let golden = |name: &str| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/dxf");
        let text = std::fs::read_to_string(path.join(name)).unwrap();
        text.replace("\r\n", "\n")
    };
    let s = Session::open(&fixture("v20-T05-annotations.stcad")).unwrap();
    let m = s.model();
    let view = app_api::resolve_view(m, &app_api::ViewInput::Plan("Topo".into())).unwrap();
    let f =
        app_api::i18n::Formatter::new(app_api::i18n::Locale::EnUs, app_api::i18n::UnitSystem::SiKn);
    let dxf = app_api::export::dxf(m, view, &f).unwrap().text;
    assert_eq!(dxf.replace("\r\n", "\n"), golden("v20-T05-plan-Topo.dxf"));

    let s = Session::open(&fixture("v7-T03-portal-designed.stcad")).unwrap();
    let m = s.model();
    let beam = &m.elements[&m.resolve("V1").unwrap()];
    let dxf = app_api::drawings::detail_dxf(m, beam).unwrap();
    assert_eq!(dxf.replace("\r\n", "\n"), golden("v7-T03-V1.dxf"));
}
