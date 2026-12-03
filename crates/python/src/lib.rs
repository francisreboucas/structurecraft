//! An embedded Python interpreter (RustPython 0.6, RFC 0009): it runs a script with a **host**
//! that answers the script's `_host.call(method, json)`, collects what it prints and returns the
//! traceback of an uncaught exception. It knows nothing about StructureCraft.
//!
//! The interpreter runs on a thread of its own with a large stack. A host call crosses back to
//! the thread that called [`run`], which answers it with the host it borrowed: the host needs
//! neither `Send` nor `'static`. [`Server`] keeps an interpreter alive to serve requests (plugin
//! packages written in Python).
//!
//! The standard library is the one RustPython freezes into the binary (`math`, `json`, `re`,
//! `datetime`, `itertools`…); C extensions such as numpy are not available.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use rustpython::InterpreterBuilderExt;
use rustpython_vm::{
    AsObject, InterpreterBuilder, PyResult, VirtualMachine, pymodule, scope::Scope,
};

/// Stack of the interpreter's thread: RustPython recurses deeply.
const STACK: usize = 64 << 20;

/// What a script calls.
pub trait Host {
    /// Answers `_host.call(method, args)`: `args` and the result are JSON text. An error is
    /// raised in Python by the module that wraps `_host` (as `{"error": …}`).
    fn call(&mut self, method: &str, args: &str) -> Result<String, String>;
    /// Text the script printed (stdout and stderr), as it comes.
    fn output(&mut self, _text: &str) {}
}

/// A script to run.
#[derive(Debug, Clone, Default)]
pub struct Script {
    pub source: String,
    /// Shown in tracebacks and as `__file__`.
    pub filename: String,
    /// `sys.argv[1:]`.
    pub args: Vec<String>,
    /// Modules importable by name, as Python source (`("structurecraft", "...")`).
    pub modules: Vec<(String, String)>,
    /// Folders put first on `sys.path` (the script's own, to import its neighbours).
    pub path: Vec<PathBuf>,
}

/// How a script ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// Everything it printed.
    pub output: String,
    /// The traceback of the exception that stopped it; `None` when it ran to the end or
    /// called `sys.exit()` with 0 or nothing.
    pub error: Option<String>,
}

enum Msg {
    Call(String, String),
    Out(String),
    Done(Option<String>),
}

/// What `_host` reaches on the interpreter's thread.
#[derive(Default)]
struct Ctx {
    /// To the caller of [`run`]; `None` in a [`Server`], whose prints go to stderr.
    tx: Option<Sender<Msg>>,
    replies: Option<Receiver<Result<String, String>>>,
    modules: Vec<(String, String)>,
    argv: Vec<String>,
    path: Vec<String>,
    /// A [`Server`]'s current request and its reply.
    request: String,
    reply: Option<String>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

#[pymodule]
mod _host {
    use super::{CTX, Msg};

    /// `{"ok": result}` or `{"error": message}`.
    #[pyfunction]
    fn call(method: String, args: String) -> String {
        let reply = CTX.with(|c| {
            let c = c.borrow();
            let (Some(tx), Some(rx)) = (&c.tx, &c.replies) else {
                return Err("no host to call in a plugin package".to_string());
            };
            tx.send(Msg::Call(method, args))
                .map_err(|_| "the host is gone".to_string())?;
            rx.recv().map_err(|_| "the host is gone".to_string())?
        });
        match reply {
            Ok(json) => format!("{{\"ok\":{json}}}"),
            Err(e) => serde_json::json!({ "error": e }).to_string(),
        }
    }

    #[pyfunction]
    fn out(text: String) {
        CTX.with(|c| match &c.borrow().tx {
            Some(tx) => {
                let _ = tx.send(Msg::Out(text));
            }
            None => eprint!("{text}"),
        });
    }

    #[pyfunction]
    fn argv() -> String {
        CTX.with(|c| serde_json::to_string(&c.borrow().argv).unwrap_or_default())
    }

    #[pyfunction]
    fn path() -> String {
        CTX.with(|c| serde_json::to_string(&c.borrow().path).unwrap_or_default())
    }

    #[pyfunction]
    fn modules() -> String {
        CTX.with(|c| {
            let c = c.borrow();
            let names: Vec<&String> = c.modules.iter().map(|m| &m.0).collect();
            serde_json::to_string(&names).unwrap_or_default()
        })
    }

    #[pyfunction]
    fn source(name: String) -> String {
        CTX.with(|c| {
            c.borrow()
                .modules
                .iter()
                .find(|m| m.0 == name)
                .map(|m| m.1.clone())
                .unwrap_or_default()
        })
    }

    #[pyfunction]
    fn request() -> String {
        CTX.with(|c| c.borrow().request.clone())
    }

    #[pyfunction]
    fn reply(text: String) {
        CTX.with(|c| c.borrow_mut().reply = Some(text));
    }
}

/// Run before the script: prints go to the host, `sys.argv`, `sys.path` and the host's modules.
const PRELUDE: &str = r#"
import sys, json, types, _host
class _HostOut:
    def write(self, s):
        _host.out(s)
        return len(s)
    def flush(self):
        pass
    def isatty(self):
        return False
sys.stdout = sys.stderr = _HostOut()
sys.argv = json.loads(_host.argv())
for p in reversed(json.loads(_host.path())):
    sys.path.insert(0, p)
for name in json.loads(_host.modules()):
    m = types.ModuleType(name)
    m.__file__ = "<" + name + ">"
    sys.modules[name] = m
    exec(compile(_host.source(name), "<" + name + ">", "exec"), m.__dict__)
"#;

/// Defined in a [`Server`]'s script: calls the function named by the request's `method`.
const SERVE: &str = r#"
import _host as _stcad_host
def _stcad_serve(line):
    import json as _json, traceback as _tb
    try:
        req = _json.loads(line)
        method = req.get("method") or ""
        f = globals().get(method)
        if method == "hello" and f is None:
            return _json.dumps({"hello": True})
        if method.startswith("_") or not callable(f):
            return _json.dumps({"error": "unknown method " + method})
        return _json.dumps(f(req))
    except Exception as ex:
        _tb.print_exc()
        return _json.dumps({"error": type(ex).__name__ + ": " + str(ex)})
"#;

fn interpreter() -> rustpython_vm::Interpreter {
    let b = InterpreterBuilder::new().init_stdlib();
    let def = _host::module_def(&b.ctx);
    b.add_native_module(def).build()
}

/// The traceback of `e`, or `None` for `sys.exit()` with 0 or nothing.
fn failure(vm: &VirtualMachine, e: &rustpython_vm::builtins::PyBaseExceptionRef) -> Option<String> {
    if e.fast_isinstance(vm.ctx.exceptions.system_exit) {
        let args = e.args();
        let code = args.first();
        let ok = match code {
            None => true,
            Some(c) => vm.is_none(c) || c.try_to_value::<i64>(vm).is_ok_and(|n| n == 0),
        };
        if ok {
            return None;
        }
    }
    let mut s = String::new();
    let _ = vm.write_exception(&mut s, e);
    Some(s)
}

/// Runs `source` in `scope` as file `filename`.
fn exec(vm: &VirtualMachine, scope: Scope, source: &str, filename: &str) -> PyResult<()> {
    vm.run_string(scope, source, filename).map(drop)
}

/// A fresh scope for a script: `__name__` and `__file__` set.
fn script_scope(vm: &VirtualMachine, name: &str, filename: &str) -> PyResult<Scope> {
    let scope = vm.new_scope_with_builtins();
    let file = serde_json::to_string(filename).unwrap_or_else(|_| "\"<script>\"".into());
    exec(
        vm,
        scope.clone(),
        &format!("__name__ = {name:?}\n__file__ = {file}\n"),
        "<init>",
    )?;
    Ok(scope)
}

fn paths(p: &[PathBuf]) -> Vec<String> {
    p.iter()
        .map(|p| {
            std::path::absolute(p)
                .unwrap_or_else(|_| p.clone())
                .display()
                .to_string()
        })
        .collect()
}

/// Runs a script to its end, answering its host calls with `host` on this thread.
pub fn run(script: Script, host: &mut dyn Host) -> Outcome {
    let (tx, rx) = channel::<Msg>();
    let (reply_tx, reply_rx) = channel::<Result<String, String>>();
    let done = tx.clone();
    let spawned = std::thread::Builder::new()
        .name("python".into())
        .stack_size(STACK)
        .spawn(move || {
            let filename = if script.filename.is_empty() {
                "<script>".to_string()
            } else {
                script.filename.clone()
            };
            let mut argv = vec![filename.clone()];
            argv.extend(script.args);
            CTX.with(|c| {
                *c.borrow_mut() = Ctx {
                    tx: Some(tx),
                    replies: Some(reply_rx),
                    modules: script.modules,
                    argv,
                    path: paths(&script.path),
                    ..Ctx::default()
                }
            });
            let error = interpreter().enter(|vm| {
                let r = exec(vm, vm.new_scope_with_builtins(), PRELUDE, "<prelude>")
                    .and_then(|_| script_scope(vm, "__main__", &filename))
                    .and_then(|scope| exec(vm, scope, &script.source, &filename));
                r.err().and_then(|e| failure(vm, &e))
            });
            let _ = done.send(Msg::Done(error));
        });
    let mut output = String::new();
    if let Err(e) = spawned {
        return Outcome {
            output,
            error: Some(format!("cannot start the interpreter: {e}")),
        };
    }
    loop {
        match rx.recv() {
            Ok(Msg::Call(method, args)) => {
                let _ = reply_tx.send(host.call(&method, &args));
            }
            Ok(Msg::Out(text)) => {
                host.output(&text);
                output.push_str(&text);
            }
            Ok(Msg::Done(error)) => return Outcome { output, error },
            Err(_) => {
                return Outcome {
                    output,
                    error: Some("the interpreter stopped".into()),
                };
            }
        }
    }
}

/// Runs statements for a console: what they print, then the value of the last one when it is
/// an expression (as `repr`, unless `None`), as the interactive interpreter shows it. `setup`
/// runs first in the same globals (imports).
pub fn eval(
    source: &str,
    setup: &str,
    modules: Vec<(String, String)>,
    host: &mut dyn Host,
) -> Outcome {
    let wrapped = format!(
        "{setup}\n{CONSOLE}_stcad_console({})\n",
        serde_json::to_string(source).unwrap_or_default()
    );
    run(
        Script {
            source: wrapped,
            filename: "<console>".into(),
            modules,
            ..Script::default()
        },
        host,
    )
}

/// Runs a console's source in the module's globals, showing the value of a last expression.
const CONSOLE: &str = r#"
def _stcad_console(src):
    import ast
    tree = ast.parse(src, "<console>", "exec")
    last = None
    if tree.body and isinstance(tree.body[-1], ast.Expr):
        last = ast.Expression(tree.body.pop().value)
    exec(compile(tree, "<console>", "exec"), globals())
    if last is not None:
        value = eval(compile(last, "<console>", "eval"), globals())
        if value is not None:
            print(repr(value))
"#;

type Job = (String, Sender<Result<String, String>>);

/// An interpreter kept alive on its thread with a script loaded, answering requests by calling
/// the script's function named by their `method` with the request (a dict) and sending back
/// what it returns (as JSON). The script's `__name__` is `"__plugin__"`, so a
/// `if __name__ == "__main__":` block (a stdio loop for `command` packages) does not run.
pub struct Server {
    jobs: Sender<Job>,
}

impl Server {
    /// Loads the script; its error (a traceback) when it does not run to its end.
    pub fn start(source: String, filename: String, path: Vec<PathBuf>) -> Result<Server, String> {
        let (jobs, rx) = channel::<Job>();
        let (ready_tx, ready) = channel::<Result<(), String>>();
        std::thread::Builder::new()
            .name(format!("python {filename}"))
            .stack_size(STACK)
            .spawn(move || {
                CTX.with(|c| {
                    *c.borrow_mut() = Ctx {
                        argv: vec![filename.clone()],
                        path: paths(&path),
                        ..Ctx::default()
                    }
                });
                interpreter().enter(|vm| {
                    let loaded = exec(vm, vm.new_scope_with_builtins(), PRELUDE, "<prelude>")
                        .and_then(|_| script_scope(vm, "__plugin__", &filename))
                        .and_then(|scope| {
                            exec(vm, scope.clone(), &source, &filename)?;
                            exec(vm, scope.clone(), SERVE, "<serve>")?;
                            Ok(scope)
                        });
                    let scope = match loaded {
                        Ok(s) => {
                            let _ = ready_tx.send(Ok(()));
                            s
                        }
                        Err(e) => {
                            let _ =
                                ready_tx
                                    .send(Err(failure(vm, &e)
                                        .unwrap_or_else(|| "the script exited".into())));
                            return;
                        }
                    };
                    for (req, back) in rx {
                        CTX.with(|c| {
                            let mut c = c.borrow_mut();
                            c.request = req;
                            c.reply = None;
                        });
                        let r = exec(
                            vm,
                            scope.clone(),
                            "_stcad_host.reply(_stcad_serve(_stcad_host.request()))",
                            "<serve>",
                        );
                        let reply = match r {
                            Ok(()) => CTX
                                .with(|c| c.borrow_mut().reply.take())
                                .ok_or_else(|| "no reply".to_string()),
                            Err(e) => Err(failure(vm, &e).unwrap_or_else(|| "exited".into())),
                        };
                        let _ = back.send(reply);
                    }
                });
            })
            .map_err(|e| format!("cannot start the interpreter: {e}"))?;
        match ready.recv() {
            Ok(Ok(())) => Ok(Server { jobs }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("the interpreter stopped".into()),
        }
    }

    /// Sends a request (JSON text) and waits for the reply, at most `timeout`. After an error
    /// other than the script's own reply, the server is no longer usable.
    pub fn request(&self, line: &str, timeout: Duration) -> Result<String, String> {
        let (tx, rx) = channel();
        self.jobs
            .send((line.to_string(), tx))
            .map_err(|_| "the interpreter stopped".to_string())?;
        match rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(RecvTimeoutError::Timeout) => {
                Err(format!("no reply within {} s", timeout.as_secs_f64()))
            }
            Err(RecvTimeoutError::Disconnected) => Err("the interpreter stopped".into()),
        }
    }
}

#[cfg(test)]
mod tests;
