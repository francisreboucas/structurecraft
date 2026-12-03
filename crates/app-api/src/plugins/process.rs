//! The process of a package: started on the first request, kept alive, and killed and started
//! again after a timeout, a crash or a reply that is not JSON (RFC 0009, protocol version 2).
//! A package with a `script` is served the same way by the embedded Python interpreter, on a
//! thread of its own instead of a process.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command as Process, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use serde_json::Value;

/// Version of the protocol sent in every request.
pub const PROTOCOL: u32 = 2;
/// Longest request or reply line, in bytes.
pub const MAX_LINE: usize = 64 << 20;
/// How long a reply may take unless `STCAD_PLUGIN_TIMEOUT` (seconds) says otherwise.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

/// A failed request.
#[derive(Debug, Clone, PartialEq)]
pub enum PluginError {
    /// The plugin answered `{"error": "…"}`: it is running and stays so.
    Reply(String),
    /// The process could not start, stopped, timed out or answered garbage; it was killed.
    Process(String),
}

impl std::fmt::Display for PluginError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PluginError::Reply(e) | PluginError::Process(e) => f.write_str(e),
        }
    }
}

enum Running {
    Process {
        child: Child,
        stdin: ChildStdin,
        lines: Receiver<Result<String, String>>,
    },
    Script(python::Server),
}

impl Running {
    fn stop(self) {
        if let Running::Process { mut child, .. } = self {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The process serving a package's contributions.
pub struct PluginProcess {
    /// Package id, for messages.
    name: String,
    command: Vec<String>,
    /// A Python file served by the embedded interpreter instead of `command`.
    script: Option<PathBuf>,
    dir: PathBuf,
    timeout: Duration,
    state: Mutex<Option<Running>>,
}

impl PluginProcess {
    pub fn new(name: &str, command: Vec<String>, dir: &Path) -> Self {
        let timeout = std::env::var("STCAD_PLUGIN_TIMEOUT")
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|s| s.is_finite() && *s > 0.0)
            .map(Duration::from_secs_f64)
            .unwrap_or(DEFAULT_TIMEOUT);
        PluginProcess {
            name: name.to_string(),
            command,
            script: None,
            // absolute: the process runs in it and its relative arguments resolve from it
            dir: std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf()),
            timeout,
            state: Mutex::new(None),
        }
    }

    /// The process (or interpreter) serving a package in `dir`, if it has a command or a script.
    pub fn of(m: &super::Manifest, dir: &Path) -> Option<Self> {
        if let Some(s) = &m.script {
            let mut p = PluginProcess::new(&m.id, vec![], dir);
            p.script = Some(p.dir.join(s));
            return Some(p);
        }
        (!m.command.is_empty()).then(|| PluginProcess::new(&m.id, m.command.clone(), dir))
    }

    pub fn with_timeout(mut self, t: Duration) -> Self {
        self.timeout = t;
        self
    }

    /// Whether the process is running now.
    pub fn is_running(&self) -> bool {
        self.state.lock().is_ok_and(|g| g.is_some())
    }

    fn resolve(&self, arg: &str) -> PathBuf {
        let p = Path::new(arg);
        if p.is_relative() && self.dir.join(p).exists() {
            self.dir.join(p)
        } else {
            p.to_path_buf()
        }
    }

    fn start(&self) -> Result<Running, String> {
        if let Some(file) = &self.script {
            let source = std::fs::read_to_string(file)
                .map_err(|e| format!("{}: cannot read {}: {e}", self.name, file.display()))?;
            return python::Server::start(
                source,
                file.display().to_string(),
                vec![self.dir.clone()],
            )
            .map(Running::Script)
            .map_err(|e| format!("{}: {} failed to load:\n{e}", self.name, file.display()));
        }
        let program = self.resolve(&self.command[0]);
        let args: Vec<PathBuf> = self.command[1..].iter().map(|a| self.resolve(a)).collect();
        let spawn = |program: &Path| {
            let mut cmd = Process::new(program);
            cmd.args(&args)
                .current_dir(&self.dir)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit());
            #[cfg(windows)]
            {
                // no console window flashing up behind the desktop app
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            cmd.spawn()
        };
        // "python" is "python3" on some systems and the other way round
        let mut child = spawn(&program)
            .or_else(|e| match program.to_str() {
                Some("python") => spawn(Path::new("python3")),
                Some("python3") => spawn(Path::new("python")),
                _ => Err(e),
            })
            .map_err(|e| format!("{}: cannot start {}: {e}", self.name, program.display()))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let (tx, lines) = channel();
        // a thread per process reads its replies, so that a request can give up waiting
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                let res = (&mut r).take(MAX_LINE as u64 + 1).read_line(&mut line);
                let msg = match res {
                    Ok(0) => Err("the process stopped".to_string()),
                    Ok(n) if n > MAX_LINE => Err("the reply is too long".to_string()),
                    Ok(_) => Ok(line),
                    Err(e) => Err(e.to_string()),
                };
                let stop = msg.is_err();
                if tx.send(msg).is_err() || stop {
                    break;
                }
            }
        });
        Ok(Running::Process {
            child,
            stdin,
            lines,
        })
    }

    /// Sends one request (`protocol` is added) and waits for its reply.
    pub fn request(&self, mut req: Value) -> Result<Value, PluginError> {
        if let Some(o) = req.as_object_mut() {
            o.insert("protocol".into(), PROTOCOL.into());
        }
        let line = req.to_string();
        if line.len() > MAX_LINE {
            return Err(PluginError::Reply(format!(
                "{}: the request is too long ({} MiB)",
                self.name,
                line.len() >> 20
            )));
        }
        let mut guard = self
            .state
            .lock()
            .map_err(|_| PluginError::Process(format!("{}: plugin lock poisoned", self.name)))?;
        if guard.is_none() {
            *guard = Some(self.start().map_err(PluginError::Process)?);
        }
        let text: Result<String, String> = match guard.as_mut().expect("started") {
            Running::Script(server) => server.request(&line, self.timeout),
            Running::Process { stdin, lines, .. } => {
                match writeln!(stdin, "{line}").and_then(|_| stdin.flush()) {
                    Err(e) => Err(format!("cannot write to the process: {e}")),
                    Ok(()) => match lines.recv_timeout(self.timeout) {
                        Ok(r) => r,
                        Err(RecvTimeoutError::Timeout) => {
                            Err(format!("no reply within {} s", self.timeout.as_secs_f64()))
                        }
                        Err(RecvTimeoutError::Disconnected) => Err("the process stopped".into()),
                    },
                }
            }
        };
        let reply: Result<Value, String> = text.and_then(|t| {
            serde_json::from_str::<Value>(&t).map_err(|e| format!("the reply is not JSON ({e})"))
        });
        match reply {
            Ok(v) => match v.get("error") {
                Some(e) => Err(PluginError::Reply(format!(
                    "{}: {}",
                    self.name,
                    e.as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| e.to_string())
                ))),
                None => Ok(v),
            },
            Err(e) => {
                // start again on the next request
                if let Some(dead) = guard.take() {
                    dead.stop();
                }
                Err(PluginError::Process(format!(
                    "{}: {e}; the plugin process was stopped",
                    self.name
                )))
            }
        }
    }
}

impl Drop for PluginProcess {
    fn drop(&mut self) {
        if let Ok(mut g) = self.state.lock()
            && let Some(r) = g.take()
        {
            r.stop();
        }
    }
}
