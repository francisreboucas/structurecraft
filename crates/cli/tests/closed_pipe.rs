//! `stcad` when nobody reads its output any more, as in `stcad catalog | head`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A pipe whose reader is closed before the command starts, so every write to it fails.
fn closed_pipe() -> Stdio {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    writer.into()
}

fn stcad(args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_stcad"));
    c.args(args).env_remove("STCAD_LANG");
    c
}

/// The exit code and the error output of a command that prints to a closed pipe.
fn unread(args: &[&str]) -> (Option<i32>, String) {
    let o = stcad(args)
        .stdout(closed_pipe())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    (o.status.code(), String::from_utf8(o.stderr).unwrap())
}

fn project(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("p.stcad")
}

#[test]
fn a_listing_ends_quietly() {
    for args in [&["workspaces"][..], &["workspaces", "--json"]] {
        assert_eq!(unread(args), (Some(0), String::new()), "{args:?}");
    }
}

#[test]
fn changes_are_saved_and_exit_codes_kept() {
    let file = project("closed-pipe");
    let f = file.to_str().unwrap();
    let new = ["new", f, "--name", "Pipe", "--workspace", "br-abnt"];
    assert_eq!(unread(&new), (Some(0), String::new()));

    // the same beam drawn twice: a clash, so `--fail-on-error` must still return 3
    for name in ["B1", "B2"] {
        let add = [
            "member",
            "add",
            f,
            "--kind",
            "beam",
            "--from",
            "0,0,3",
            "--to",
            "5,0,3",
            "--material",
            "C30",
            "--section",
            "20x50",
            "--name",
            name,
        ];
        assert_eq!(unread(&add), (Some(0), String::new()));
    }
    let clash = ["clash", f, "--fail-on-error"];
    assert_eq!(unread(&clash), (Some(3), String::new()));

    let read = stcad(&clash).output().unwrap();
    let text = String::from_utf8(read.stdout).unwrap();
    assert!(text.contains("B1") && text.contains("B2"), "{text}");
}

#[test]
fn errors_nobody_reads_keep_their_exit_code() {
    let status = stcad(&["info", "no-such-project.stcad"])
        .stdout(closed_pipe())
        .stderr(closed_pipe())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(1));
}
