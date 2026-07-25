//! Integration tests for the substrate verbs (verify / apply / history). They touch
//! the filesystem + git + a compile check, so they spawn the real binary in a private
//! temp git repo — the same way an agent would call them.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const SRC: &str = "#include <stdio.h>\n\
int add(int a, int b) {\n\
    return a - b;\n\
}\n\
int main(void) { return add(1, 2); }\n";

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_pith")
}

fn repo(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pith_verbs_{}", tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("m.c"), SRC).unwrap();
    let git = |args: &[&str]| {
        Command::new("git").current_dir(&d).args(args).output().unwrap();
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "t@t"]);
    git(&["config", "user.name", "t"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "init"]);
    d
}

fn run(dir: &PathBuf, args: &[&str]) -> Output {
    Command::new(bin()).current_dir(dir).args(args).output().unwrap()
}

#[test]
fn verify_exists_confirms_real_refutes_hallucinated() {
    let d = repo("exists");
    assert_eq!(run(&d, &["verify", "exists", "add"]).status.code(), Some(0));
    let out = run(&d, &["verify", "exists", "addd_typo"]);
    assert_eq!(out.status.code(), Some(1), "hallucinated symbol must REFUTE");
    assert!(String::from_utf8_lossy(&out.stdout).contains("REFUTED"));
}

#[test]
fn verify_calls_and_cite() {
    let d = repo("calls");
    assert_eq!(run(&d, &["verify", "calls", "main", "add"]).status.code(), Some(0));
    assert_eq!(run(&d, &["verify", "calls", "add", "main"]).status.code(), Some(1));
    // citation check: line 3 really contains "return a - b"
    assert_eq!(run(&d, &["verify", "cite", "m.c:3", "return a - b"]).status.code(), Some(0));
    assert_eq!(run(&d, &["verify", "cite", "m.c:3", "return a + b"]).status.code(), Some(1));
}

#[test]
fn apply_dry_run_leaves_file_intact() {
    let d = repo("dry");
    fs::write(d.join("body.txt"), "{\n    return a + b;\n}").unwrap();
    let out = run(&d, &["apply", "add", "--body-file", "body.txt", "--dry-run"]);
    assert!(out.status.success());
    assert!(fs::read_to_string(d.join("m.c")).unwrap().contains("a - b"), "dry-run must not write");
}

#[test]
fn apply_lands_when_check_passes() {
    let d = repo("pass");
    fs::write(d.join("body.txt"), "{\n    return a + b;\n}").unwrap();
    let out = run(&d, &["apply", "add", "--body-file", "body.txt", "--check", "gcc -c m.c -o /dev/null"]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let m = fs::read_to_string(d.join("m.c")).unwrap();
    assert!(m.contains("a + b"), "edit should land");
    assert!(m.contains("#include <stdio.h>"), "rest of file preserved");
}

#[test]
fn apply_rolls_back_when_check_fails() {
    let d = repo("fail");
    fs::write(d.join("body.txt"), "{\n    return a + b oops;\n}").unwrap();
    let out = run(&d, &["apply", "add", "--body-file", "body.txt", "--check", "gcc -c m.c -o /dev/null"]);
    assert_eq!(out.status.code(), Some(1), "failing check must fail");
    let m = fs::read_to_string(d.join("m.c")).unwrap();
    assert!(m.contains("a - b"), "file must be rolled back to the original");
    assert!(!m.contains("oops"), "no broken text left behind");
}

#[test]
fn apply_refuses_unknown_symbol() {
    let d = repo("unknown");
    fs::write(d.join("body.txt"), "{}").unwrap();
    let out = run(&d, &["apply", "nope", "--body-file", "body.txt"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(fs::read_to_string(d.join("m.c")).unwrap().contains("a - b"), "nothing touched");
}

#[test]
fn brief_gives_one_shot_dossier() {
    let d = repo("brief");
    let out = run(&d, &["brief", "add"]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("add"), "names the symbol");
    assert!(s.contains("sig"), "has a signature line");
    // main() calls add() → add's caller is main
    assert!(s.contains("callers") && s.contains("main"), "lists callers: {}", s);
    assert!(s.contains("impact"), "has blast radius");
}

#[test]
fn history_lists_commits() {
    let d = repo("hist");
    let out = run(&d, &["history", "add"]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains("init"), "should show the init commit");
}
