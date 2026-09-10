//! The read half (`read` / `outline` / `at`) and the path-addressed edit ops
//! (`create` / `prepend` / `append` / `lines`).
//!
//! Together these are what lets a change run end to end inside pith: find the line,
//! name the symbol, read the code, land the edit, roll it all back if the check fails.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const SRC: &str = "use std::fmt;\n\
\n\
/// Adds two numbers.\n\
pub fn add(a: i32, b: i32) -> i32 {\n\
    a + b\n\
}\n\
\n\
fn helper() -> i32 {\n\
    add(1, 2)\n\
}\n";

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_pith")
}

fn repo(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pith_rw_{}", tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("src")).unwrap();
    fs::write(d.join("src/m.rs"), SRC).unwrap();
    d
}

fn run(dir: &PathBuf, args: &[&str]) -> Output {
    Command::new(bin()).current_dir(dir).args(args).output().unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string()
}

#[test]
fn read_returns_the_bytes_whole_or_ranged() {
    let d = repo("read");
    let all = run(&d, &["read", "src/m.rs"]);
    assert!(all.status.success());
    let t = stdout(&all);
    assert!(t.contains("1\tuse std::fmt;"), "line-numbered from 1: {}", t);
    assert!(t.contains("10 lines total"), "announces the size: {}", t);

    let ranged = stdout(&run(&d, &["read", "src/m.rs:4-5"]));
    assert!(ranged.contains("4\tpub fn add"), "range starts where asked: {}", ranged);
    assert!(!ranged.contains("8\tfn helper"), "range ends where asked: {}", ranged);
    // An explicit range is not a truncation, so it must not be announced as one.
    assert!(!ranged.contains("more line(s)"), "explicit range is not truncation: {}", ranged);

    // A missing file is an error the caller can act on, not a silent empty read.
    assert_eq!(run(&d, &["read", "nope.rs"]).status.code(), Some(1));
}

#[test]
fn show_of_a_path_reads_instead_of_missing() {
    let d = repo("show");
    // `show` is symbol-shaped, but a path is the other half of reading — it must not
    // dead-end as "no match" when the caller clearly named a file.
    let t = stdout(&run(&d, &["show", "src/m.rs:1-2"]));
    assert!(t.contains("1\tuse std::fmt;"), "show fell through to read: {}", t);
}

#[test]
fn outline_lists_every_definition_with_its_span() {
    let d = repo("outline");
    let o = run(&d, &["outline", "src/m.rs"]);
    assert!(o.status.success());
    let t = stdout(&o);
    assert!(t.contains("2 definitions"), "counts them: {}", t);
    assert!(t.contains("pub fn add(a: i32, b: i32) -> i32"), "carries the signature: {}", t);
    assert!(t.contains("4-6"), "carries the line span: {}", t);
    assert!(t.contains("8-10"), "and the second one: {}", t);

    // A directory outlines every source file under it.
    let dir = stdout(&run(&d, &["outline", "src"]));
    assert!(dir.contains("src/m.rs"), "directory walk names the file: {}", dir);
}

#[test]
fn at_names_the_symbol_that_owns_a_line() {
    let d = repo("at");
    let o = run(&d, &["at", "src/m.rs:5"]);
    assert!(o.status.success(), "a line inside a function is a hit");
    let t = stdout(&o);
    assert!(t.contains("in  add"), "names the owner: {}", t);
    assert!(t.contains("lines 4-6"), "and its span: {}", t);
    assert!(t.contains("→ 5\t"), "marks the line asked about: {}", t);

    // A top-level line has no owner — that is an answer, not a failure to report.
    let top = run(&d, &["at", "src/m.rs:1"]);
    assert!(stdout(&top).contains("top level"), "{}", stdout(&top));

    // Several sites at once: a whole traceback resolves in one call.
    let multi = stdout(&run(&d, &["at", "src/m.rs:5", "src/m.rs:9"]));
    assert!(multi.contains("in  add") && multi.contains("in  helper"), "{}", multi);

    // A path with no line is a usage error that says what to type instead.
    assert_eq!(run(&d, &["at", "src/m.rs"]).status.code(), Some(2));
}

#[test]
fn path_ops_create_prepend_append_and_patch_lines() {
    let d = repo("ops");
    let plan = "create src/new.rs\n<<<\npub fn fresh() -> i32 { 7 }\n>>>\n\
                prepend src/m.rs\n<<<\n// top matter\n>>>\n\
                append src/m.rs\n<<<\n// tail matter\n>>>\n\
                lines src/m.rs:5-5\n<<<\n    a + b + 0\n>>>\n";
    fs::write(d.join("plan.txt"), plan).unwrap();

    let dry = stdout(&run(&d, &["edit", "--plan", "plan.txt", "--dry-run"]));
    assert!(dry.contains("create src/new.rs"), "dry-run names the create: {}", dry);
    assert!(!d.join("src/new.rs").exists(), "dry-run writes nothing");

    let o = run(&d, &["edit", "--plan", "plan.txt"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let m = fs::read_to_string(d.join("src/m.rs")).unwrap();
    assert!(m.starts_with("// top matter\nuse std::fmt;"), "prepend lands first: {:?}", m);
    assert!(m.trim_end().ends_with("// tail matter"), "append lands last: {:?}", m);
    assert!(m.contains("    a + b + 0\n"), "the line range was replaced: {:?}", m);
    assert!(!m.contains("    a + b\n"), "…and the old line is gone: {:?}", m);
    assert_eq!(fs::read_to_string(d.join("src/new.rs")).unwrap(), "pub fn fresh() -> i32 { 7 }\n");
}

#[test]
fn create_refuses_to_clobber_and_rolls_back_whole() {
    let d = repo("rollback");
    fs::write(d.join("plan.txt"), "create src/m.rs\n<<<\nnope\n>>>\n").unwrap();
    let o = run(&d, &["edit", "--plan", "plan.txt"]);
    assert_eq!(o.status.code(), Some(2), "clobbering an existing file is refused");
    assert_eq!(fs::read_to_string(d.join("src/m.rs")).unwrap(), SRC, "and nothing was written");

    // A failing check must take the new file AND the directory it needed with it.
    fs::write(
        d.join("plan2.txt"),
        "create deep/nest/n.rs\n<<<\npub fn z() {}\n>>>\nprepend src/m.rs\n<<<\n// x\n>>>\n",
    )
    .unwrap();
    let o = run(&d, &["edit", "--plan", "plan2.txt", "--check", "false"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(!d.join("deep").exists(), "rollback reclaims the directories it made");
    assert_eq!(fs::read_to_string(d.join("src/m.rs")).unwrap(), SRC, "and restores the rest");
}

#[test]
fn changed_names_the_symbols_a_diff_lands_in() {
    let d = repo("changed");
    let git = |args: &[&str]| {
        Command::new("git").current_dir(&d).args(args).output().unwrap();
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "t@t"]);
    git(&["config", "user.name", "t"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "init"]);

    // Nothing changed yet: that is exit 1, and it says so.
    assert_eq!(run(&d, &["changed"]).status.code(), Some(1));

    fs::write(d.join("src/m.rs"), SRC.replace("a + b", "a + b + 1")).unwrap();
    let o = run(&d, &["changed"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let t = stdout(&o);
    assert!(t.contains("add"), "names the symbol the hunk landed in: {}", t);
    assert!(!t.contains("helper "), "and not the one it did not: {}", t);
}
