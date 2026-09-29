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
    // Which definitions are API changes how they are edited, and TypeScript's `export`
    // sits on a node above the function, so the signature slice cannot be trusted to say.
    assert!(t.contains("pub function"), "marks the exported one: {}", t);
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

    // A deleted file's new side is /dev/null. Its hunks used to be credited to whatever
    // file came before it in the diff — a symbol reported as touched that was not.
    fs::write(d.join("src/gone.rs"), "pub fn doomed() -> i32 {\n    0\n}\n").unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-qm", "add"]);
    fs::remove_file(d.join("src/gone.rs")).unwrap();
    fs::write(d.join("src/m.rs"), SRC.replace("a + b", "a + b + 2")).unwrap();
    let t = stdout(&run(&d, &["changed"]));
    assert!(t.contains("deleted: src/gone.rs"), "the deletion is reported: {}", t);
    assert!(!t.contains("doomed"), "and its symbols are not called touched: {}", t);
    assert!(t.contains("add"), "the real edit is still named: {}", t);
}

#[test]
fn move_carries_the_definition_and_its_doc_to_another_file() {
    let d = repo("move");
    fs::write(d.join("src/other.rs"), "fn other() {}\n").unwrap();
    fs::write(d.join("plan.txt"), "move add src/other.rs\n").unwrap();
    let o = run(&d, &["edit", "--plan", "plan.txt"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));

    let from = fs::read_to_string(d.join("src/m.rs")).unwrap();
    assert!(!from.contains("pub fn add"), "gone from the source file: {:?}", from);
    // A move that strands the doc comment above nothing is a move that broke the docs.
    assert!(!from.contains("Adds two numbers"), "the doc went with it: {:?}", from);

    let to = fs::read_to_string(d.join("src/other.rs")).unwrap();
    assert!(to.contains("/// Adds two numbers."), "doc landed: {:?}", to);
    assert!(to.contains("pub fn add(a: i32, b: i32) -> i32 {\na + b\n}"), "body verbatim: {:?}", to);

    // Moving into a file that does not exist yet is a normal thing to mean — "pull this
    // helper out into its own module" — and a failed check must take the new file with it.
    fs::write(d.join("plan3.txt"), "move helper src/util/new.rs\n").unwrap();
    let o = run(&d, &["edit", "--plan", "plan3.txt", "--check", "false"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(!d.join("src/util").exists(), "a rolled-back move leaves nothing behind");
    assert!(run(&d, &["edit", "--plan", "plan3.txt"]).status.success());
    assert!(fs::read_to_string(d.join("src/util/new.rs")).unwrap().contains("fn helper"));

    // Moving into the file it already lives in is a mistake worth refusing.
    fs::write(d.join("plan2.txt"), "move add src/other.rs\n").unwrap();
    assert_eq!(run(&d, &["edit", "--plan", "plan2.txt"]).status.code(), Some(2));
}

#[test]
fn delete_takes_the_doc_block_with_it() {
    let d = repo("deldoc");
    fs::write(d.join("plan.txt"), "delete add\n").unwrap();
    assert!(run(&d, &["edit", "--plan", "plan.txt"]).status.success());
    let m = fs::read_to_string(d.join("src/m.rs")).unwrap();
    assert!(!m.contains("Adds two numbers"), "orphaned doc left behind: {:?}", m);
    assert!(m.contains("fn helper"), "the neighbour survived: {:?}", m);
}

#[test]
fn at_scrapes_the_sites_out_of_a_pasted_traceback() {
    use std::io::Write;
    use std::process::Stdio;
    let d = repo("trace");
    let mut c = Command::new(bin())
        .current_dir(&d)
        .args(["at", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Three toolchains' shapes at once: Rust's `at path:line:col`, a bare `path:line`,
    // and Python's `File "path", line N`. Only real files may resolve.
    let trace = "thread panicked at src/m.rs:5:9:\n\
                 note: run with RUST_BACKTRACE=1\n\
                 src/m.rs:9: in helper\n\
                 File \"src/m.rs\", line 4, in add\n\
                 version 1.2:3 of nothing\n";
    c.stdin.as_mut().unwrap().write_all(trace.as_bytes()).unwrap();
    let o = c.wait_with_output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let t = String::from_utf8_lossy(&o.stdout);
    assert!(t.contains("in  add"), "resolved the Rust frame: {}", t);
    assert!(t.contains("in  helper"), "resolved the bare frame: {}", t);
    assert!(!t.contains("1.2:3"), "prose is not a frame: {}", t);
}

#[test]
fn the_walk_skips_what_no_project_owns() {
    let d = std::env::temp_dir().join("pith_walk_skips");
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("src")).unwrap();
    fs::create_dir_all(d.join(".venv/lib")).unwrap();
    fs::create_dir_all(d.join("node_modules/pkg")).unwrap();
    fs::create_dir_all(d.join("generated")).unwrap();
    fs::write(d.join("src/m.rs"), "pub fn mine() {}\n").unwrap();
    fs::write(d.join(".venv/lib/dep.py"), "def vendored_thing():\n    pass\n").unwrap();
    fs::write(d.join("node_modules/pkg/i.js"), "function packaged_thing() {}\n").unwrap();
    fs::write(d.join("generated/g.rs"), "pub fn generated_thing() {}\n").unwrap();
    // NOT a git repo — which is exactly when this used to go wrong: the walker honoured
    // .gitignore only inside a repository, so a twenty-thousand-file .venv got parsed.
    fs::write(d.join(".gitignore"), "generated/\n").unwrap();

    let t = stdout(&run(&d, &["symbols", "thing"]));
    assert!(!t.contains("vendored_thing"), "a .venv is never the project's source: {}", t);
    assert!(!t.contains("packaged_thing"), "nor is node_modules: {}", t);
    assert!(!t.contains("generated_thing"), ".gitignore must apply outside a repo too: {}", t);
    assert!(stdout(&run(&d, &["symbols", "mine"])).contains("mine"), "and the real source is still found");
}

#[test]
fn ctx_gives_the_body_its_helpers_and_its_callers_in_one_call() {
    let d = repo("ctx");
    fs::write(
        d.join("src/m.rs"),
        "/// Adds two numbers.\npub fn add(a: i32, b: i32) -> i32 {\n    scale(a) + b\n}\n\n\
         /// Doubles it.\nfn scale(n: i32) -> i32 {\n    n * 2\n}\n\n\
         fn caller() -> i32 {\n    add(1, 2)\n}\n",
    )
    .unwrap();
    let o = run(&d, &["ctx", "add"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let t = stdout(&o);
    assert!(t.contains("scale(a) + b"), "the body is there: {}", t);
    // The point of the verb: the helper's SIGNATURE, without a second round-trip.
    assert!(t.contains("fn scale(n: i32) -> i32"), "the helper's signature: {}", t);
    assert!(t.contains("Doubles it."), "and its doc: {}", t);
    assert!(t.contains("in caller"), "and who would break: {}", t);

    let j = stdout(&run(&d, &["ctx", "add", "--json"]));
    assert!(j.starts_with('{') && j.contains("\"calls\""), "json is one object: {}", j);
    assert!(j.contains("\"name\":\"scale\""), "with the helper named: {}", j);

    assert_eq!(run(&d, &["ctx", "no_such_fn"]).status.code(), Some(1));
}

#[test]
fn an_edit_that_does_not_parse_is_refused_before_anything_is_written() {
    let d = repo("syntax");
    fs::write(d.join("plan.txt"), "body add\n<<<\n{\n    let x = 1;\n>>>\n").unwrap();
    let o = run(&d, &["edit", "--plan", "plan.txt"]);
    assert_eq!(o.status.code(), Some(2), "an unbalanced body is a refusal, not a write");
    assert!(String::from_utf8_lossy(&o.stderr).contains("does not parse"), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(fs::read_to_string(d.join("src/m.rs")).unwrap(), SRC, "the tree is untouched");

    // …and `apply` gates the same way, since it is the same hazard through another door.
    fs::write(d.join("body.txt"), "{\n    let x = 1;\n").unwrap();
    let o = run(&d, &["apply", "add", "--body-file", "body.txt"]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(fs::read_to_string(d.join("src/m.rs")).unwrap(), SRC);

    // A valid edit still lands — the gate must not be a blanket refusal.
    fs::write(d.join("ok.txt"), "body add\n<<<\n{\n    a + b + 1\n}\n>>>\n").unwrap();
    assert!(run(&d, &["edit", "--plan", "ok.txt"]).status.success());
    assert!(fs::read_to_string(d.join("src/m.rs")).unwrap().contains("a + b + 1"));
}

#[test]
fn a_query_from_a_subdirectory_still_sees_the_whole_project() {
    let d = repo("root");
    fs::create_dir_all(d.join("tests")).unwrap();
    fs::write(d.join("tests/t.rs"), "fn a_test() {\n    add(1, 2);\n}\n").unwrap();
    let git = |args: &[&str]| {
        Command::new("git").current_dir(&d).args(args).output().unwrap();
    };
    git(&["init", "-q"]);

    // From src/, the caller in tests/ used to be simply absent — which reads as "nothing
    // calls this", and then as "it is dead". The scope is the project, not the cwd.
    let sub = d.join("src");
    let t = stdout(&run(&sub, &["callers", "add"]));
    assert!(t.contains("a_test"), "the caller outside this directory is found: {}", t);
    assert!(t.contains("../tests/t.rs"), "and named relative to where I stand: {}", t);

    // …unless the subtree really is the question.
    let here = stdout(&run(&sub, &["callers", "add", "--here"]));
    assert!(!here.contains("a_test"), "--here scopes back down: {}", here);
    assert!(here.contains("helper"), "and still answers within it: {}", here);
}

#[test]
fn files_is_the_cheap_index_and_says_what_is_in_scope() {
    let d = repo("files");
    fs::write(d.join("src/other.rs"), "fn z() {}\n").unwrap();
    fs::write(d.join("notes.txt"), "not source\n").unwrap();
    let t = stdout(&run(&d, &["files"]));
    assert!(t.contains("src/m.rs") && t.contains("src/other.rs"), "lists the source: {}", t);
    assert!(!t.contains("notes.txt"), "and only what it parses: {}", t);
    assert!(t.contains("Rust"), "with the language: {}", t);

    assert!(stdout(&run(&d, &["files", "other"])).contains("other.rs"), "filters by substring");
    // "no match" on a filter is an answer with the scope in it, not a dead end.
    let miss = run(&d, &["files", "nowhere"]);
    assert_eq!(miss.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&miss.stderr).contains("2 seen"), "{}", String::from_utf8_lossy(&miss.stderr));
}

#[test]
fn path_on_changed_filters_the_report_not_the_blast_radius() {
    let d = repo("scoped");
    fs::create_dir_all(d.join("tests")).unwrap();
    fs::write(d.join("tests/t.rs"), "fn a_test() {\n    add(1, 2);\n}\n").unwrap();
    let git = |args: &[&str]| {
        Command::new("git").current_dir(&d).args(args).output().unwrap();
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "t@t"]);
    git(&["config", "user.name", "t"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "init"]);
    fs::write(d.join("src/m.rs"), SRC.replace("a + b", "a + b + 1")).unwrap();
    fs::write(d.join("tests/t.rs"), "fn a_test() {\n    add(2, 3);\n}\n").unwrap();

    // Scoping the report must not scope the graph: `add` is reached from tests/, and
    // saying "0 reach it" because the caller narrowed the report is a false number.
    let t = stdout(&run(&d, &["changed", "--path", "src/"]));
    assert!(t.contains("add"), "reports the scoped file's symbol: {}", t);
    assert!(!t.contains("a_test"), "and not the other file's: {}", t);
    assert!(!t.contains("0 reach it"), "reach is measured against everything: {}", t);
}

#[test]
fn expect_anchors_a_line_range_against_drift() {
    let d = repo("expect");
    fs::write(d.join("notes.md"), "alpha\nbeta\ngamma\n").unwrap();

    // The anchor holds: the edit lands.
    fs::write(d.join("ok.txt"), "lines notes.md:2-2 --expect beta\n<<<\nBETA\n>>>\n").unwrap();
    assert!(run(&d, &["edit", "--plan", "ok.txt"]).status.success());
    assert_eq!(fs::read_to_string(d.join("notes.md")).unwrap(), "alpha\nBETA\ngamma\n");

    // The anchor does not hold: a stale line number must be an error, not a silent
    // overwrite of whatever now lives there. This file has no grammar, so the syntax
    // gate cannot catch it — the anchor is the only guard.
    fs::write(d.join("bad.txt"), "lines notes.md:2-2 --expect beta\n<<<\nWRONG\n>>>\n").unwrap();
    let o = run(&d, &["edit", "--plan", "bad.txt"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("drifted"), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(fs::read_to_string(d.join("notes.md")).unwrap(), "alpha\nBETA\ngamma\n", "nothing written");
}

#[test]
fn glib_attribute_macros_do_not_trip_the_syntax_gate() {
    // Valid C the C grammar reads as an ERROR: an identifier where a type goes, a stray
    // one at file scope, an attribute with arguments. The gate must let it through…
    let d = repo("glib");
    let ok = "create k.h\n<<<\nG_BEGIN_DECLS\n\
G_GNUC_UNUSED static int k(const char *p G_GNUC_UNUSED)\n{\n\
\tg_autofree char *e = g_strdup(p);\n\treturn e != NULL;\n}\n\
void say(const char *fmt, ...) G_GNUC_PRINTF (1, 2);\n\
G_END_DECLS\n>>>\n";
    fs::write(d.join("ok.txt"), ok).unwrap();
    let o = run(&d, &["edit", "--plan", "ok.txt"]);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(fs::read_to_string(d.join("k.h")).unwrap().contains("g_autofree char *e"), "written verbatim, macros and all");

    // …and still refuse what really is broken, macros or not.
    fs::write(d.join("bad.txt"), "create bad.c\n<<<\nvoid f(void)\n{\n\tg_autofree char *e = NULL;\n>>>\n").unwrap();
    let o = run(&d, &["edit", "--plan", "bad.txt"]);
    assert_eq!(o.status.code(), Some(2), "an unbalanced body is still refused");
    assert!(!d.join("bad.c").exists(), "and nothing is written");
}

#[test]
fn expect_reads_the_same_with_or_without_quotes() {
    let d = repo("expectq");
    // Shell habit: the anchor arrives quoted. The quotes are not part of the line.
    fs::write(d.join("q.txt"), "lines src/m.rs:3-3 --expect \"Adds two\"\n<<<\n/// Adds two integers.\n>>>\n").unwrap();
    let o = run(&d, &["edit", "--plan", "q.txt"]);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(fs::read_to_string(d.join("src/m.rs")).unwrap().contains("/// Adds two integers."));
    // A quoted anchor that is not on the line is still a refusal.
    fs::write(d.join("n.txt"), "lines src/m.rs:3-3 --expect 'not here'\n<<<\nWRONG\n>>>\n").unwrap();
    assert_eq!(run(&d, &["edit", "--plan", "n.txt"]).status.code(), Some(2));
    assert!(fs::read_to_string(d.join("src/m.rs")).unwrap().contains("/// Adds two integers."), "untouched");
}

/// `--fmt` runs the language's formatter on every touched file after the splice and
/// before the check — so plan text need not be hand-indented — and a failed check still
/// restores the original bytes, formatting included.
#[test]
fn edit_fmt_formats_what_it_touched() {
    if Command::new("rustfmt").arg("--version").output().map(|o| !o.status.success()).unwrap_or(true) {
        eprintln!("rustfmt not installed — skipping");
        return;
    }
    let d = repo("fmt");
    fs::write(d.join("Cargo.toml"), "[package]\nname = \"m\"\nedition = \"2021\"\n").unwrap();
    let plan = d.join("plan.txt");
    fs::write(&plan, "body helper\n<<<\n{ let x=add(1,2);   x*2 }\n>>>\n").unwrap();

    let out = run(&d, &["edit", "--plan", plan.to_str().unwrap(), "--fmt"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stderr).contains("formatted src/m.rs (rustfmt)"), "{}", String::from_utf8_lossy(&out.stderr));
    let now = fs::read_to_string(d.join("src/m.rs")).unwrap();
    assert!(now.contains("    let x = add(1, 2);\n    x * 2\n"), "not formatted:\n{}", now);

    fs::write(d.join("src/m.rs"), SRC).unwrap();
    let out = run(&d, &["edit", "--plan", plan.to_str().unwrap(), "--fmt", "--check", "false"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(fs::read_to_string(d.join("src/m.rs")).unwrap(), SRC, "rollback must undo the formatting too");
}
