//! The desktop app hosting MCP (single-writer topology): the app listens on a loopback socket
//! and writes `project.stcad.mcp.json` with the port and a random token. `stcad mcp project.stcad`
//! finds that file and becomes a stdio↔socket bridge, so agents work on the app's in-memory
//! session — one writer, and proposals appear in the app as they are made. Requests are handled on
//! the app's thread when it calls [`Host::poll`]; sockets are served by background threads.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use app_api::Session;
use app_api::i18n::Formatter;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{ClientState, McpServer};

/// Contents of the lock file next to the project.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HostInfo {
    pub port: u16,
    pub token: String,
    pub pid: u32,
}

/// `project.stcad` → `project.stcad.mcp.json`.
pub fn lock_path(project: &Path) -> PathBuf {
    let mut s = project.as_os_str().to_owned();
    s.push(".mcp.json");
    PathBuf::from(s)
}

/// The running host of a project, if its lock file names a port that accepts connections.
pub fn find(project: &Path) -> Option<(HostInfo, TcpStream)> {
    let text = std::fs::read_to_string(lock_path(project)).ok()?;
    let info: HostInfo = serde_json::from_str(&text).ok()?;
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], info.port));
    let stream = TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(500)).ok()?;
    Some((info, stream))
}

enum Incoming {
    Open(u64, Sender<String>),
    Line(u64, String),
    Closed(u64),
}

struct Client {
    tx: Sender<String>,
    state: Option<ClientState>,
}

pub struct Host {
    rx: Receiver<Incoming>,
    clients: HashMap<u64, Client>,
    lock: PathBuf,
    info: HostInfo,
}

impl Host {
    /// Starts listening for `project` and writes its lock file.
    pub fn start(project: &Path) -> std::io::Result<Host> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let info = HostInfo {
            port: listener.local_addr()?.port(),
            token: app_api::core_bim::Id::new().to_string(),
            pid: std::process::id(),
        };
        let lock = lock_path(project);
        std::fs::write(
            &lock,
            serde_json::to_string_pretty(&info).unwrap_or_default(),
        )?;
        let (tx, rx) = channel();
        let token = info.token.clone();
        std::thread::spawn(move || {
            let mut next = 0u64;
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                next += 1;
                let id = next;
                let (tx, token) = (tx.clone(), token.clone());
                std::thread::spawn(move || serve(id, stream, &token, tx));
            }
        });
        Ok(Host {
            rx,
            clients: HashMap::new(),
            lock,
            info,
        })
    }

    pub fn info(&self) -> &HostInfo {
        &self.info
    }

    /// Whether this host serves `project`.
    pub fn serves(&self, project: &Path) -> bool {
        lock_path(project) == self.lock
    }

    /// Connected agents.
    pub fn clients(&self) -> usize {
        self.clients.len()
    }

    /// Handles the pending requests against `session` and sends the subscribed clients their
    /// change notifications. Returns whether anything was handled (the app then redraws).
    pub fn poll(&mut self, session: &mut Session, fmt: &Formatter) -> bool {
        let mut busy = false;
        while let Ok(msg) = self.rx.try_recv() {
            busy = true;
            match msg {
                Incoming::Open(id, tx) => {
                    self.clients.insert(
                        id,
                        Client {
                            tx,
                            state: Some(ClientState::new(session)),
                        },
                    );
                }
                Incoming::Closed(id) => {
                    self.clients.remove(&id);
                }
                Incoming::Line(id, line) => {
                    let Some(c) = self.clients.get_mut(&id) else {
                        continue;
                    };
                    let state = c.state.take().unwrap_or_else(|| ClientState::new(session));
                    let mut srv = McpServer::with_client(&mut *session, *fmt, state);
                    let resp = match serde_json::from_str::<Value>(&line) {
                        Ok(m) => srv.handle(&m),
                        Err(e) => Some(serde_json::json!({ "jsonrpc": "2.0", "id": null,
                            "error": { "code": -32700, "message": format!("parse error: {e}") } })),
                    };
                    c.state = Some(srv.into_client());
                    if let Some(r) = resp {
                        let _ = c.tx.send(r.to_string());
                    }
                }
            }
        }
        for c in self.clients.values_mut() {
            let Some(state) = c.state.take() else {
                continue;
            };
            if !state.has_subscriptions() {
                c.state = Some(state);
                continue;
            }
            let mut srv = McpServer::with_client(&mut *session, *fmt, state);
            for n in srv.pending_notifications() {
                let _ = c.tx.send(n.to_string());
            }
            c.state = Some(srv.into_client());
        }
        busy
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        // only our own lock: another app instance may have replaced it
        let ours = std::fs::read_to_string(&self.lock)
            .ok()
            .and_then(|t| serde_json::from_str::<HostInfo>(&t).ok())
            .is_some_and(|i| i == self.info);
        if ours {
            let _ = std::fs::remove_file(&self.lock);
        }
    }
}

/// One connection: the first line must be the token; then lines go to the app and replies come
/// back through the client's channel.
fn serve(id: u64, stream: TcpStream, token: &str, tx: Sender<Incoming>) {
    let Ok(write_half) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    if reader.read_line(&mut first).is_err() || first.trim() != token {
        return;
    }
    let (out_tx, out_rx) = channel::<String>();
    if tx.send(Incoming::Open(id, out_tx)).is_err() {
        return;
    }
    std::thread::spawn(move || {
        let mut w = write_half;
        for line in out_rx {
            if writeln!(w, "{line}").and_then(|_| w.flush()).is_err() {
                break;
            }
        }
    });
    for line in reader.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if tx.send(Incoming::Line(id, line)).is_err() {
            return;
        }
    }
    let _ = tx.send(Incoming::Closed(id));
}

/// `stcad mcp` when the app hosts the project: relays stdin to the app and the app's replies
/// and notifications to stdout until either side closes.
pub fn bridge(info: &HostInfo, stream: TcpStream) -> std::io::Result<()> {
    let mut up = stream.try_clone()?;
    writeln!(up, "{}", info.token)?;
    up.flush()?;
    let down = BufReader::new(stream);
    let relay = std::thread::spawn(move || {
        let mut out = std::io::stdout();
        for line in down.lines() {
            let Ok(line) = line else { break };
            if writeln!(out, "{line}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    });
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        writeln!(up, "{line}")?;
        up.flush()?;
    }
    let _ = up.shutdown(std::net::Shutdown::Write);
    let _ = relay.join();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_api::i18n::{Locale, UnitSystem};

    /// An agent connected through the host edits the host's session in memory.
    #[test]
    fn requests_run_on_the_hosts_session() {
        let dir = std::env::temp_dir().join(format!("stcad-host-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let project = dir.join("p.stcad");
        let mut session = Session::new("p", "en-US");
        session.save_as(&project, true).unwrap();
        let fmt = Formatter::new(Locale::EnUs, UnitSystem::SiKn);
        let mut host = Host::start(&project).unwrap();
        let (info, stream) = find(&project).expect("lock file and port");
        let mut w = stream.try_clone().unwrap();
        let mut r = BufReader::new(stream);
        writeln!(w, "{}", info.token).unwrap();
        let send = |w: &mut TcpStream, v: Value| writeln!(w, "{v}").unwrap();
        send(
            &mut w,
            serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize",
            "params":{"protocolVersion":"2025-06-18","clientInfo":{"name":"host-test","version":"1"}}}),
        );
        let mut line = String::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while line.is_empty() && std::time::Instant::now() < deadline {
            host.poll(&mut session, &fmt);
            r.get_mut()
                .set_read_timeout(Some(std::time::Duration::from_millis(50)))
                .unwrap();
            let _ = r.read_line(&mut line);
        }
        let v: Value = serde_json::from_str(&line).expect("initialize reply");
        assert_eq!(v["id"], 1);
        assert_eq!(host.clients(), 1);
        drop(host);
        assert!(!lock_path(&project).exists(), "lock removed with the host");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
