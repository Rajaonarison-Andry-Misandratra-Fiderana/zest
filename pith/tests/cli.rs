//! CLI-level regression tests: spawn the actual binary and check command dispatch,
//! exit codes, and cwd scoping. Engine tests call `search_file` directly and so miss
//! bugs in argument parsing / the command match (e.g. a dropped `grep` arm) — these
//! close that gap.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const FIXTURE: &str = r#"
struct G { int field; void *win; };
static struct G g;

void setup(void) {
    g.field = 1;                 // write to g.field
}

const char *MARK = "sentinel-string";
"#;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_pith")
}

/// A private working dir per test (avoids parallel-test races), seeded with FIXTURE.
fn workdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pith_cli_{}", tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("f.c"), FIXTURE).unwrap();
    d
}

fn run(dir: &PathBuf, args: &[&str]) -> Output {
    Command::new(bin()).current_dir(dir).args(args).output().unwrap()
}

#[test]
fn cli_grep_command_is_registered() {
    // Regression: `grep` was once dropped from the command match and fell through to
    // "unknown command". It must dispatch and find a string literal.
    let d = workdir("grep");
    let out = run(&d, &["grep", "sentinel-string"]);
    assert!(out.status.success(), "grep exited {:?}: {}", out.status, String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains("MARK"));
}

#[test]
fn cli_writes_dotted_path() {
    let d = workdir("writes");
    let out = run(&d, &["writes", "g.field"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("g.field = 1"));
}

#[test]
fn cli_unknown_command_exits_2() {
    let d = workdir("unknown");
    let out = run(&d, &["frobnicate", "x"]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn cli_no_match_exits_1_and_names_root() {
    let d = workdir("nomatch");
    let out = run(&d, &["defs", "does_not_exist_anywhere"]);
    assert_eq!(out.status.code(), Some(1));
    // the no-match message must name where it searched, so a wrong-cwd 0 is diagnosable
    assert!(String::from_utf8_lossy(&out.stderr).contains("under"));
}

#[test]
fn cli_callees_reports_what_a_fn_calls() {
    // `callees F` = what F calls (complement of `calls`, which reports F's call SITES).
    let d = std::env::temp_dir().join("pith_cli_callees");
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("m.c"), "int add(int a,int b){return a+b;}\nint compute(void){return add(1,2);}\n").unwrap();
    let out = run(&d, &["callees", "compute"]);
    assert!(out.status.success(), "callees exited {:?}", out.status);
    assert!(String::from_utf8_lossy(&out.stdout).contains("add"), "compute calls add");
    // a leaf function calls nothing → exit 1, not a crash
    assert_eq!(run(&d, &["callees", "add"]).status.code(), Some(1));
    // missing arg → usage error, never a panic on positional[0]
    assert_eq!(run(&d, &["callees"]).status.code(), Some(2));
    assert_eq!(run(&d, &["impact"]).status.code(), Some(2));
}

#[test]
fn cli_did_you_mean_on_typo() {
    // A near-miss (the real name contains the typo as a substring) is offered on stderr,
    // so a hallucinated-by-one-char symbol self-corrects instead of dead-ending.
    let d = workdir("typo");
    let out = run(&d, &["defs", "setu"]); // real symbol is `setup`
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("did you mean") && err.contains("setup"), "suggestion: {}", err);
    // a truly-unknown name offers nothing (no false suggestion)
    let out = run(&d, &["defs", "zzqqxx"]);
    assert!(!String::from_utf8_lossy(&out.stderr).contains("did you mean"));
}

#[test]
fn cli_every_command_dispatches() {
    // Smoke: each command name must be recognised (exit 0 or 1, never 2 = unknown).
    let d = workdir("all");
    for args in [
        vec!["defs", "setup"],
        vec!["sig", "setup"],
        vec!["show", "setup"],
        vec!["refs", "g"],
        vec!["callers", "setup"],
        vec!["calls", "setup"],
        vec!["writes", "field"],
        vec!["members", "G"],
        vec!["dispatch", "setup"],
        vec!["bundle", "setup"],
        vec!["grep", "MARK"],
        vec!["impact", "setup"],
        vec!["callees", "setup"],
        vec!["path", "setup", "MARK"],
    ] {
        let out = run(&d, &args);
        assert_ne!(out.status.code(), Some(2), "command {:?} not registered", args);
    }
}
