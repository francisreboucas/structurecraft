use std::time::Duration;

use super::*;

/// Echoes calls and counts them.
#[derive(Default)]
struct Echo {
    calls: Vec<(String, String)>,
}

impl Host for Echo {
    fn call(&mut self, method: &str, args: &str) -> Result<String, String> {
        self.calls.push((method.into(), args.into()));
        if method == "fail" {
            return Err("refused".into());
        }
        Ok(format!("{{\"echo\": {args}}}"))
    }
}

fn script(src: &str) -> Script {
    Script {
        source: src.into(),
        filename: "test.py".into(),
        ..Script::default()
    }
}

#[test]
fn a_script_prints_and_calls_its_host() {
    let mut h = Echo::default();
    let o = run(
        script(
            "import json, math, _host\n\
             r = json.loads(_host.call('ping', json.dumps({'v': math.sqrt(16)})))\n\
             print('got', r['ok']['echo']['v'])\n\
             e = json.loads(_host.call('fail', '{}'))\n\
             print(e['error'])\n",
        ),
        &mut h,
    );
    assert_eq!(o.error, None);
    assert_eq!(o.output, "got 4.0\nrefused\n");
    assert_eq!(h.calls.len(), 2);
    assert_eq!(h.calls[0].0, "ping");
}

#[test]
fn an_exception_gives_its_traceback_and_exit_zero_is_success() {
    let mut h = Echo::default();
    let o = run(
        script("print('a')\ndef f():\n    raise ValueError('boom')\nf()\n"),
        &mut h,
    );
    let tb = o.error.expect("failed");
    assert!(tb.contains("ValueError: boom"), "{tb}");
    assert!(tb.contains("test.py"), "{tb}");
    assert_eq!(o.output, "a\n");

    assert_eq!(run(script("import sys\nsys.exit()"), &mut h).error, None);
    assert_eq!(run(script("import sys\nsys.exit(0)"), &mut h).error, None);
    assert!(
        run(script("import sys\nsys.exit(3)"), &mut h)
            .error
            .is_some()
    );
    let syntax = run(script("def ("), &mut h).error.expect("syntax error");
    assert!(syntax.contains("SyntaxError"), "{syntax}");
}

#[test]
fn modules_argv_and_name_are_set() {
    let mut h = Echo::default();
    let o = run(
        Script {
            source: "import sys, greet\nprint(__name__, sys.argv[1:], greet.hello('x'))".into(),
            filename: "main.py".into(),
            args: vec!["--n".into(), "3".into()],
            modules: vec![(
                "greet".into(),
                "def hello(n):\n    return 'hi ' + n\n".into(),
            )],
            ..Script::default()
        },
        &mut h,
    );
    assert_eq!(o.error, None);
    assert_eq!(o.output, "__main__ ['--n', '3'] hi x\n");
}

#[test]
fn eval_shows_a_lone_expression() {
    let mut h = Echo::default();
    assert_eq!(eval("1 + 2", "", vec![], &mut h).output, "3\n");
    assert_eq!(
        eval("x = 2\nprint(x * 5)", "import math", vec![], &mut h).output,
        "10\n"
    );
    assert_eq!(eval("None", "", vec![], &mut h).output, "");
    // the last statement's value, after the others ran
    assert_eq!(
        eval(
            "y = math.sqrt(9)
print('a')
y * 2",
            "import math",
            vec![],
            &mut h
        )
        .output,
        "a
6.0
"
    );
}

#[test]
fn a_server_answers_requests_by_method() {
    let src = "def double(req):\n    return {'v': req['v'] * 2}\n\
               def bad(req):\n    raise KeyError('k')\n\
               if __name__ == '__main__':\n    raise SystemExit('the stdio loop must not run')\n";
    let s = Server::start(src.into(), "plugin.py".into(), vec![]).unwrap();
    let t = Duration::from_secs(30);
    assert_eq!(
        s.request(r#"{"method":"double","v":21}"#, t).unwrap(),
        r#"{"v": 42}"#
    );
    assert!(
        s.request(r#"{"method":"hello"}"#, t)
            .unwrap()
            .contains("hello")
    );
    assert!(
        s.request(r#"{"method":"nope"}"#, t)
            .unwrap()
            .contains("unknown method nope")
    );
    assert!(
        s.request(r#"{"method":"_stcad_serve"}"#, t)
            .unwrap()
            .contains("unknown")
    );
    assert!(
        s.request(r#"{"method":"bad"}"#, t)
            .unwrap()
            .contains("KeyError")
    );
    // still serving after the script's own errors
    assert_eq!(
        s.request(r#"{"method":"double","v":1}"#, t).unwrap(),
        r#"{"v": 2}"#
    );

    let e = Server::start("raise RuntimeError('no')".into(), "p.py".into(), vec![])
        .err()
        .unwrap();
    assert!(e.contains("RuntimeError: no"), "{e}");
}
