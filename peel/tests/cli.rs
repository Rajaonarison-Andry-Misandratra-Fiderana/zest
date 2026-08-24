//! peel end-to-end tests, run against a real git repository built on the fly.
//!
//! peel is the one tool whose answers come from git rather than from the AST, so a
//! library-level test proves almost nothing: what has to hold is that the git plumbing,
//! the symbol range and the bisect driver agree with each other on a real history. Each
//! test therefore constructs a small repo with a KNOWN culprit commit and checks that
//! peel names it.
//!
//! `regress` is the one that matters most — it drives `git bisect` on its own, finds its
//! own known-good commit and must always leave the tree as it found it. A test is the
//! only honest way to know it still does.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_peel")
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git").current_dir(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
}

fn run(dir: &PathBuf, args: &[&str]) -> Output {
    Command::new(bin()).current_dir(dir).args(args).output().unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string()
}

/// A repo with four commits. `add` is correct until the third commit breaks it, and the
/// fourth touches an unrelated function — so a tool that simply returns HEAD is wrong.
///
/// Returns (dir, short sha of the breaking commit).
fn repo(tag: &str) -> (PathBuf, String) {
    let d = std::env::temp_dir().join(format!("peel_cli_{}", tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();

    git(&d, &["init", "-q", "-b", "main"]);
    git(&d, &["config", "user.email", "t@t"]);
    git(&d, &["config", "user.name", "t"]);
    // Independent of the developer's global git config.
    git(&d, &["config", "commit.gpgsign", "false"]);

    let write = |body: &str, other: &str| {
        fs::write(
            d.join("m.c"),
            format!(
                "int add(int a, int b) {{\n    {}\n}}\n\nint unrelated(int x) {{\n    return {};\n}}\n\nint main(void) {{\n    return add(2, 2) == 4 ? 0 : 1;\n}}\n",
                body, other
            ),
        )
        .unwrap();
    };

    write("return a + b;", "x");
    git(&d, &["add", "-A"]);
    git(&d, &["commit", "-qm", "init: add works"]);

    write("return a + b;", "x + 1");
    git(&d, &["add", "-A"]);
    git(&d, &["commit", "-qm", "chore: touch unrelated"]);

    write("return a - b;", "x + 1"); // ← the culprit
    git(&d, &["add", "-A"]);
    git(&d, &["commit", "-qm", "refactor: rewrite add"]);
    let bad = String::from_utf8_lossy(
        &Command::new("git").current_dir(&d).args(["rev-parse", "--short", "HEAD"]).output().unwrap().stdout,
    )
    .trim()
    .to_string();

    write("return a - b;", "x + 2");
    git(&d, &["add", "-A"]);
    git(&d, &["commit", "-qm", "chore: touch unrelated again"]);

    (d, bad)
}

#[test]
fn when_reports_the_commits_that_touched_the_symbols_own_lines() {
    let (d, bad) = repo("when");
    let out = run(&d, &["when", "add"]);
    assert!(out.status.success(), "when exited {:?}: {}", out.status, String::from_utf8_lossy(&out.stderr));
    let s = stdout(&out);
    assert!(s.contains(&bad), "the commit that rewrote add is missing:\n{}", s);
    // Line-precise history: the "touch unrelated" commits changed a different function,
    // so they must not appear. That precision is peel's whole reason to exist.
    assert!(!s.contains("touch unrelated"), "file-level noise leaked into when:\n{}", s);
}

#[test]
fn blame_attributes_the_symbols_lines_to_the_commit_that_wrote_them() {
    let (d, bad) = repo("blame");
    let out = run(&d, &["blame", "add"]);
    assert!(out.status.success());
    assert!(stdout(&out).contains(&bad), "blame did not name the rewrite:\n{}", stdout(&out));
}

#[test]
fn suspects_ranks_the_breaking_commit_above_unrelated_noise() {
    let (d, bad) = repo("suspects");
    let out = run(&d, &["suspects", "add"]);
    assert!(out.status.success(), "suspects exited {:?}", out.status);
    let s = stdout(&out);
    let pos_bad = match s.find(&bad) {
        Some(p) => p,
        None => panic!("the culprit is not in the ranking:\n{}", s),
    };
    if let Some(pos_noise) = s.find("touch unrelated again") {
        assert!(pos_bad < pos_noise, "an unrelated commit outranked the culprit:\n{}", s);
    }
}

#[test]
fn regress_bisects_driverless_and_names_the_culprit() {
    let (d, bad) = repo("regress");
    if !Command::new("cc").arg("--version").output().map(|o| o.status.success()).unwrap_or(false) {
        eprintln!("skipping: no C compiler on PATH");
        return;
    }
    // Exit 0 while `add` is correct, non-zero after the rewrite — a real signal to follow.
    let out = run(&d, &["regress", "--test", "cc -o a.out m.c && ./a.out", "--symbol", "add"]);
    let s = stdout(&out);
    assert!(out.status.success(), "regress exited {:?}: {}\n{}", out.status, String::from_utf8_lossy(&out.stderr), s);
    assert!(s.contains("REGRESSION"), "no verdict line:\n{}", s);
    assert!(s.contains(&bad), "named the wrong commit (expected {}):\n{}", bad, s);

    // It must leave the tree exactly as it found it — a half-finished bisect is worse
    // than no answer at all.
    let head = Command::new("git").current_dir(&d).args(["rev-parse", "--abbrev-ref", "HEAD"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), "main", "bisect left the repo detached");
    assert!(!d.join(".git/BISECT_LOG").exists(), "bisect state was not cleaned up");
}

#[test]
fn regress_refuses_a_dirty_tree_and_reports_usage_errors() {
    let (d, _) = repo("dirty");
    fs::write(d.join("m.c"), "int add(int a, int b) { return 0; }\n").unwrap();
    assert_eq!(run(&d, &["regress", "--test", "true"]).status.code(), Some(2), "a dirty tree must be refused");

    let clean = repo("usage").0;
    assert_eq!(run(&clean, &["regress"]).status.code(), Some(2), "regress without --test must exit 2");
    assert_eq!(run(&clean, &["when", "no_such_symbol"]).status.code(), Some(1), "unknown symbol must exit 1");
}

#[test]
fn outside_a_git_repo_every_verb_exits_2() {
    let d = std::env::temp_dir().join("peel_cli_norepo");
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("m.c"), "int add(int a, int b) { return a + b; }\n").unwrap();
    for verb in ["when", "blame", "suspects"] {
        assert_eq!(run(&d, &[verb, "add"]).status.code(), Some(2), "{} outside a repo must exit 2", verb);
    }
}

#[test]
fn json_output_is_one_object_per_verb() {
    let (d, _) = repo("json");
    for verb in ["when", "blame", "suspects"] {
        let out = run(&d, &[verb, "add", "--json"]);
        assert!(out.status.success(), "{} --json exited {:?}", verb, out.status);
        let s = stdout(&out);
        let s = s.trim();
        assert!(s.starts_with('{') && s.ends_with('}'), "{} --json is not one object:\n{}", verb, s);
    }
}
