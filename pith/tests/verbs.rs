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

/// A temp repo carrying a header of layout #defines, for `expand`.
fn macro_repo(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pith_macros_{}", tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    fs::write(
        d.join("th.h"),
        "#define TH_BAR_H 24\n\
         #define TH_GAP 4\n\
         #define BAND (TH_BAR_H + TH_GAP*2)\n\
         #define FLAGS (1 << 3)\n\
         #define FN(x) ((x)+1)\n",
    )
    .unwrap();
    d
}

#[test]
fn expand_resolves_macros_and_evaluates() {
    let d = macro_repo("eval");
    // Transitive object-like macro → final integer.
    let out = run(&d, &["expand", "BAND"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("= 32"), "BAND should be 32: {}", String::from_utf8_lossy(&out.stdout));

    // Precedence must survive substitution: BAND*2 = 64, not 24+4*4=40.
    let out = run(&d, &["expand", "BAND * 2"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("= 64"), "precedence wrong: {}", String::from_utf8_lossy(&out.stdout));

    // Shift operator.
    assert!(String::from_utf8_lossy(&run(&d, &["expand", "FLAGS"]).stdout).contains("= 8"));

    // Function-like macro is not a constant → unresolved, exit 1.
    let out = run(&d, &["expand", "FN"]);
    assert_eq!(out.status.code(), Some(1), "function-like macro must not evaluate");

    // Unknown identifier → reported, exit 1 (never a silent 0).
    assert_eq!(run(&d, &["expand", "NOPE"]).status.code(), Some(1));

    // JSON shape for chaining.
    let out = run(&d, &["expand", "BAND", "--json"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains(r#""value":32"#));
}

#[test]
fn trace_splits_writers_and_readers_across_roots() {
    // Two "repos" coupled only by a shared cache-file path held in a #define.
    let base = std::env::temp_dir().join("pith_trace");
    let _ = fs::remove_dir_all(&base);
    let comp = base.join("compositor");
    let shell = base.join("shell");
    fs::create_dir_all(&comp).unwrap();
    fs::create_dir_all(&shell).unwrap();
    fs::write(
        comp.join("ipc.c"),
        "#define BAR_STATE_PATH \"/run/bar-state\"\n\
         void pub(void){ FILE*f=fopen(BAR_STATE_PATH,\"w\"); fprintf(f,\"x\"); }\n",
    )
    .unwrap();
    fs::write(
        shell.join("watch.c"),
        "#define BAR_STATE_PATH \"/run/bar-state\"\n\
         void watch(int i){ inotify_add_watch(i, BAR_STATE_PATH, IN_MODIFY);\n\
         FILE*f=fopen(BAR_STATE_PATH,\"r\"); fgets(b,9,f); }\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .current_dir(&comp)
        .args(["trace", "bar-state", "--root", "../shell"])
        .output()
        .unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "trace stderr: {}", String::from_utf8_lossy(&out.stderr));
    // Writer in the compositor, readers in the shell; #define lines are NOT counted.
    assert!(s.contains("WRITERS (1)"), "expected 1 writer:\n{}", s);
    assert!(s.contains("READERS (2)"), "expected 2 readers:\n{}", s);
    assert!(s.contains("ipc.c:2"), "writer site missing:\n{}", s);
    assert!(s.contains("../shell/watch.c"), "cross-repo reader missing:\n{}", s);
    assert!(!s.contains("#define"), "#define declaration must not be an access:\n{}", s);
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
    // Valid syntax, invalid program: the syntax gate must let this through so the
    // ROLLBACK path is what is being tested, not the gate in front of it.
    fs::write(d.join("body.txt"), "{\n    return a + nosuchvar;\n}").unwrap();
    let out = run(&d, &["apply", "add", "--body-file", "body.txt", "--check", "gcc -c m.c -o /dev/null"]);
    assert_eq!(out.status.code(), Some(1), "failing check must fail");
    let m = fs::read_to_string(d.join("m.c")).unwrap();
    assert!(m.contains("a - b"), "file must be rolled back to the original");
    assert!(!m.contains("nosuchvar"), "no broken text left behind");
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

// ── edit: the atomic multi-edit verb ────────────────────────────────────────

/// A two-file repo, so the all-or-nothing claim is tested across a file boundary.
fn multi_repo(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pith_edit_{}", tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("lib.c"), "int add(int a, int b) {\n    return a - b;\n}\n").unwrap();
    fs::write(
        d.join("main.c"),
        "int add(int a, int b);\n/* \"add\" here is prose, never renamed */\nint main(void) { return add(1, 2); }\n",
    )
    .unwrap();
    d
}

#[test]
fn edit_lands_every_op_atomically() {
    let d = multi_repo("land");
    fs::write(
        d.join("plan.txt"),
        "# fix the bug, add a sibling, rename across both files\n\
         body add\n<<<\n{\n    return a + b;\n}\n>>>\n\
         insert add\n<<<\nint sub(int a, int b) { return a - b; }\n>>>\n\
         rename add plus\n",
    )
    .unwrap();
    let out = run(&d, &["edit", "--plan", "plan.txt", "--check", "cc -fsyntax-only lib.c main.c"]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let lib = fs::read_to_string(d.join("lib.c")).unwrap();
    let main = fs::read_to_string(d.join("main.c")).unwrap();
    assert!(lib.contains("return a + b"), "body replaced: {}", lib);
    assert!(lib.contains("int sub("), "sibling inserted: {}", lib);
    assert!(lib.contains("int plus(int a"), "definition renamed: {}", lib);
    assert!(main.contains("return plus(1, 2)"), "call site renamed across files: {}", main);
    // The AST is what makes this safe where sed is not: prose keeps the old name.
    assert!(main.contains("\"add\" here is prose"), "string/comment untouched: {}", main);
}

/// The two slips that cost the most time in the field, fixed at the source rather than
/// documented: a `body` block that writes only the statements, and a name DECLARED in one
/// file and defined in another. The block lands balanced, and it lands in the definition —
/// aiming at the prototype used to surface as a brace complaint from the syntax gate.
#[test]
fn body_wraps_bare_statements_and_skips_the_prototype() {
    let d = multi_repo("bare_body");
    fs::write(d.join("plan.txt"), "body add\n<<<\n    return a + b;\n>>>\n").unwrap();
    let out = run(&d, &["edit", "--plan", "plan.txt", "--check", "cc -fsyntax-only lib.c main.c"]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let lib = fs::read_to_string(d.join("lib.c")).unwrap();
    assert!(lib.contains("return a + b"), "body replaced: {}", lib);
    assert_eq!(lib.matches('{').count(), 1, "exactly one brace pair: {}", lib);
    let main = fs::read_to_string(d.join("main.c")).unwrap();
    assert!(!main.contains("return a + b"), "the prototype must be untouched: {}", main);
}

#[test]
fn edit_rolls_back_every_file_when_the_check_fails() {
    let d = multi_repo("rollback");
    let before = (fs::read_to_string(d.join("lib.c")).unwrap(), fs::read_to_string(d.join("main.c")).unwrap());
    fs::write(
        d.join("plan.txt"),
        // Parses, does not compile — see the note in apply_rolls_back_when_check_fails.
        "body add\n<<<\n{\n    return a + nosuchvar;\n}\n>>>\nrename add plus\n",
    )
    .unwrap();
    let out = run(&d, &["edit", "--plan", "plan.txt", "--check", "cc -fsyntax-only lib.c main.c"]);
    assert_eq!(out.status.code(), Some(1), "a failing check is exit 1");
    let after = (fs::read_to_string(d.join("lib.c")).unwrap(), fs::read_to_string(d.join("main.c")).unwrap());
    assert_eq!(before, after, "both files must be byte-identical after a rollback");
}

/// A `--check` that ends in a pipe used to report the status of the LAST stage, so
/// `cargo test | tail` turned a red suite into "applied + verified" and left the edit on
/// disk. The check is run with `pipefail`, so the failure is the pipeline's failure.
#[test]
fn a_piped_check_that_fails_still_rolls_back() {
    let d = multi_repo("pipefail");
    let before = fs::read_to_string(d.join("lib.c")).unwrap();
    fs::write(d.join("plan.txt"), "body add\n<<<\n{\n    return a + b;\n}\n>>>\n").unwrap();
    let out = run(&d, &["edit", "--plan", "plan.txt", "--check", "false | tail -1"]);
    assert_eq!(out.status.code(), Some(1), "a failing pipeline is a failing check");
    assert_eq!(before, fs::read_to_string(d.join("lib.c")).unwrap(), "the edit must be rolled back");
}

#[test]
fn edit_refuses_before_writing_anything() {
    let d = multi_repo("refuse");
    let before = fs::read_to_string(d.join("lib.c")).unwrap();
    // The first op is fine, the second names a symbol that does not exist: the whole
    // plan must be rejected at resolution time, leaving the tree untouched.
    fs::write(d.join("plan.txt"), "body add\n<<<\n{ return a + b; }\n>>>\ndelete no_such_symbol\n").unwrap();
    let out = run(&d, &["edit", "--plan", "plan.txt"]);
    assert_eq!(out.status.code(), Some(2), "an unresolvable plan is a usage error");
    assert!(String::from_utf8_lossy(&out.stderr).contains("nothing written"));
    assert_eq!(fs::read_to_string(d.join("lib.c")).unwrap(), before, "no partial write");
}

#[test]
fn edit_refuses_a_rename_onto_an_existing_symbol() {
    let d = multi_repo("collide");
    fs::write(d.join("plan.txt"), "rename add main\n").unwrap();
    let out = run(&d, &["edit", "--plan", "plan.txt"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("already defined"));
}
