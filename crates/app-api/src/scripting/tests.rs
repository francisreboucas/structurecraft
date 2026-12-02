use crate::Session;

fn script(s: &mut Session, src: &str) -> super::Run {
    super::run(s, src, "test.py", vec!["a".into()], &mut |_| {})
}

const BEAM: &str = r#"
def beam(name, x):
    return dict(op="create_member", kind="beam", start=[x, 0, 3], end=[x + 6, 0, 3],
                material="A572-50", name=name,
                section={"type": "catalog", "designation": "W250x25.3"})
"#;

#[test]
fn a_script_reads_and_changes_the_model() {
    let mut s = Session::new("script", "en-US");
    let r = script(
        &mut s,
        &format!(
            "{BEAM}\nimport structurecraft as sc\n\
             sc.execute([beam('B1', 0)])\n\
             sc.run(**beam('B2', 10))\n\
             print(len(sc.elements('beam')), sc.element('B2')['name'], sc.args)\n\
             print(sc.summary()['revision'], sc.workspace()['id'])\n\
             print(round(sc.section('W250x25.3')['area'] * 1e4, 1))\n"
        ),
    );
    assert_eq!(r.error, None, "{}", r.output);
    let lines: Vec<&str> = r.output.lines().collect();
    assert_eq!(lines[0], "2 B2 ['a']");
    assert_eq!(lines[1], "2 br-abnt");
    assert_eq!(lines[2], "32.6");
    assert_eq!(r.commits, 2);
    // transactions of origin script, with the file as intent
    let tx = s.document().journal.last().unwrap();
    assert_eq!(tx.meta.origin, core_bim::Origin::Script);
    assert_eq!(tx.meta.intent, "script test.py");
}

#[test]
fn a_batch_is_one_transaction_and_nothing_when_it_fails() {
    let mut s = Session::new("script", "en-US");
    let r = script(
        &mut s,
        &format!(
            "{BEAM}\nimport structurecraft as sc\n\
             with sc.batch('two beams'):\n    sc.run(**beam('B1', 0))\n    sc.run(**beam('B2', 10))\n\
             try:\n    with sc.batch():\n        sc.run(**beam('B3', 20))\n        raise ValueError('stop')\n\
             except ValueError:\n    pass\n\
             try:\n    sc.run('create_member', kind='beam')\n\
             except sc.CommandError as e:\n    print('refused')\n\
             sc.undo()\nsc.redo()\n\
             print(len(sc.elements()))\n"
        ),
    );
    assert_eq!(r.error, None, "{}", r.output);
    assert_eq!(r.output, "refused\n2\n");
    assert_eq!(s.model().revision, 3);
}

#[test]
fn an_error_keeps_what_was_committed_and_eval_shows_values() {
    let mut s = Session::new("script", "en-US");
    let r = script(
        &mut s,
        &format!(
            "{BEAM}\nimport structurecraft as sc\nsc.run(**beam('B1', 0))\nsc.element('nope')\n"
        ),
    );
    let tb = r.error.expect("failed");
    assert!(tb.contains("Error: ") && tb.contains("nope"), "{tb}");
    assert_eq!(s.model().elements.len(), 1);

    let r = super::eval(&mut s, "len(sc.model()['elements'])", &mut |_| {});
    assert_eq!(r.error, None);
    assert_eq!(r.output, "1\n");
    // a lone beam is a mechanism: nothing to check, but the call works
    let r = super::eval(&mut s, "type(sc.check()).__name__", &mut |_| {});
    assert_eq!(
        (r.error, r.output.as_str()),
        (
            None, "'list'
"
        )
    );
}
