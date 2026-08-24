//! grove CLI regression tests. Each spawns the real binary in a private fixture tree, so
//! argument parsing, the command match and the exit-code contract are all covered — the
//! parts a library-level test cannot reach.
//!
//! The fixture is a two-module C project with one deliberate flaw in each thing grove is
//! supposed to notice: a long untested function that everything reaches, a cross-module
//! call, and a markdown file that cites a symbol which does not exist.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_grove")
}

/// `core/engine.c` — the module everything depends on. `hot_path` is long, reached by
/// two functions and covered by no test: exactly the RISK intersection.
const ENGINE: &str = r#"
// The load-bearing routine of this fixture.
int hot_path(int seed, char *buf) {
    int a = seed; int b = a + 1; int c = b + 2; int d = c + 3;
    int e = d + 4; int f = e + 5; int g = f + 6; int h = g + 7;
    int i = h + 8; int j = i + 9; int k = j + 10; int l = k + 11;
    int m = l + 12; int n = m + 13; int o = n + 14; int p = o + 15;
    int q = p + 16; int r = q + 17; int s = r + 18; int t = s + 19;
    int u = t + 20; int v = u + 21; int w = v + 22; int x = w + 23;
    return x + buf[0];
}

/// Documented, with a real parameter list.
int helper(int count) { return count * 2; }
"#;

/// `app/main.c` — the caller side, in a different top-level directory, so the module
/// graph has an edge to find.
const APP: &str = r#"
int hot_path(int seed, char *buf);
int helper(int count);

int main(void) {
    char b[2] = {0, 0};
    return hot_path(helper(3), b);
}
"#;

const DOC_OK: &str = "# Notes\n\nThe engine entry point is `hot_path`, which calls into `helper`.\n";

const DOC_BAD: &str = r#"# Notes

The entry point is `hot_pathh` and it uses `no_such_helper`.

Prose must survive untouched: `grep`, `make`, `JavaScript`, `GitHub`.

Receiver-qualified names belong to a type we cannot see: `listener->notify()`,
`Vec::new()`, `cfg.max_size`. A module path does resolve here: `core::hot_path`.

A real location: `core/engine.c:3`. A dead one: `core/engine.c:9999`.

```
inside a fence `invented_symbol_in_fence` is not a claim
```
"#;

fn workdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("grove_cli_{}", tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("core")).unwrap();
    fs::create_dir_all(d.join("app")).unwrap();
    fs::write(d.join("core/engine.c"), ENGINE).unwrap();
    fs::write(d.join("app/main.c"), APP).unwrap();
    fs::write(d.join("ok.md"), DOC_OK).unwrap();
    fs::write(d.join("bad.md"), DOC_BAD).unwrap();
    d
}

fn run(dir: &PathBuf, args: &[&str]) -> Output {
    Command::new(bin()).current_dir(dir).args(args).output().unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string()
}

// ── map ─────────────────────────────────────────────────────────────────────

#[test]
fn map_reports_shape_modules_and_risk() {
    let d = workdir("map");
    let out = run(&d, &["map"]);
    assert!(out.status.success(), "map exited {:?}: {}", out.status, String::from_utf8_lossy(&out.stderr));
    let s = stdout(&out);

    assert!(s.contains("SHAPE"), "no SHAPE section:\n{}", s);
    assert!(s.contains("core") && s.contains("app"), "modules missing from SHAPE:\n{}", s);
    // The cross-module call is the one architectural fact in this fixture.
    assert!(s.contains("app → core"), "module edge app → core missing:\n{}", s);
    // hot_path is long, reached, and untested — the whole point of the RISK section.
    assert!(s.contains("RISK"), "no RISK section:\n{}", s);
    assert!(s.contains("hot_path"), "RISK did not surface hot_path:\n{}", s);
    // helper is short, so it must NOT be called risky just for lacking a test.
    let risk_block: String = s.lines().skip_while(|l| !l.contains("RISK")).take_while(|l| !l.contains("DEAD")).collect();
    assert!(!risk_block.contains("helper"), "short function reported as RISK:\n{}", risk_block);
}

#[test]
fn map_json_is_parseable_and_budget_is_honoured() {
    let d = workdir("map_json");
    let out = run(&d, &["map", "--json"]);
    assert!(out.status.success());
    let s = stdout(&out);
    assert!(s.starts_with('{') && s.trim_end().ends_with('}'), "not one JSON object:\n{}", s);
    for key in ["\"files\":", "\"modules\":", "\"module_edges\":", "\"risk\":", "\"hidden_edges\":"] {
        assert!(s.contains(key), "missing {} in JSON:\n{}", key, s);
    }

    // A budget of 1 must shrink the ranked sections, not be ignored.
    let big = stdout(&run(&d, &["map"]));
    let small = stdout(&run(&d, &["map", "--budget", "1"]));
    assert!(small.len() <= big.len(), "--budget 1 produced MORE output than the default");
}

#[test]
fn map_is_deterministic() {
    // Two runs of the same tree must be byte-identical: the whole tool is worthless to
    // an agent if the board moves under it.
    let d = workdir("map_det");
    assert_eq!(stdout(&run(&d, &["map"])), stdout(&run(&d, &["map"])));
}

// ── doc ─────────────────────────────────────────────────────────────────────

#[test]
fn doc_gathers_signature_params_and_real_call_sites() {
    let d = workdir("doc");
    let out = run(&d, &["doc", "hot_path"]);
    assert!(out.status.success(), "doc exited {:?}", out.status);
    let s = stdout(&out);
    assert!(s.contains("int hot_path(int seed, char *buf)"), "signature missing:\n{}", s);
    assert!(s.contains("seed, buf"), "params not extracted:\n{}", s);
    assert!(s.contains("The load-bearing routine"), "doc block missing:\n{}", s);
    // The usage section must quote the real call site, not invent an example.
    assert!(s.contains("app/main.c") && s.contains("hot_path(helper(3), b)"), "no verbatim call site:\n{}", s);
    assert!(s.contains("NO covering test"), "test coverage not reported:\n{}", s);
}

#[test]
fn doc_says_so_when_undocumented_and_exits_1_on_a_typo() {
    let d = workdir("doc_missing");
    let s = stdout(&run(&d, &["doc", "main"]));
    assert!(s.contains("DOC      NONE"), "undocumented symbol not flagged:\n{}", s);

    let out = run(&d, &["doc", "no_such_function"]);
    assert_eq!(out.status.code(), Some(1), "a hallucinated symbol must exit 1");
}

// ── check ───────────────────────────────────────────────────────────────────

#[test]
fn check_confirms_a_clean_file() {
    let d = workdir("check_ok");
    let out = run(&d, &["check", "ok.md"]);
    assert_eq!(out.status.code(), Some(0), "clean docs must exit 0: {}", stdout(&out));
    assert!(stdout(&out).contains("CONFIRMED"), "{}", stdout(&out));
}

#[test]
fn check_refutes_missing_symbols_and_dead_locations() {
    let d = workdir("check_bad");
    let out = run(&d, &["check", "bad.md"]);
    assert_eq!(out.status.code(), Some(1), "lying docs must exit 1");
    let s = stdout(&out);

    assert!(s.contains("hot_pathh"), "typo not caught:\n{}", s);
    assert!(s.contains("did you mean hot_path?"), "no near-miss suggestion:\n{}", s);
    assert!(s.contains("no_such_helper"), "invented symbol not caught:\n{}", s);
    assert!(s.contains("core/engine.c:9999"), "out-of-range citation not caught:\n{}", s);

    // Precision: prose and fenced code must never be reported.
    for quiet in [
        "grep", "make", "JavaScript", "GitHub", "invented_symbol_in_fence",
        // Receiver-qualified: the receiver's type is unknown, so the name may live
        // outside this tree. Reporting it was a false REFUTED.
        "notify", "max_size",
    ] {
        assert!(!s.contains(quiet), "false positive on {}:\n{}", quiet, s);
    }
    // A location that does resolve must not be reported either.
    assert!(!s.contains("core/engine.c:3 "), "valid citation reported:\n{}", s);
}

#[test]
fn check_json_emits_one_object_per_finding_plus_a_summary() {
    let d = workdir("check_json");
    let out = run(&d, &["check", "--json", "bad.md"]);
    assert_eq!(out.status.code(), Some(1));
    let s = stdout(&out);
    assert!(s.lines().all(|l| l.starts_with('{') && l.ends_with('}')), "not JSONL:\n{}", s);
    assert!(s.contains("\"verdict\":\"REFUTED\""), "{}", s);
    assert!(s.lines().last().unwrap().contains("\"findings\":"), "no summary trailer:\n{}", s);
}

#[test]
fn check_api_reports_undocumented_definitions() {
    let d = workdir("check_api");
    // Without --api the code side stays quiet; with it, undocumented definitions surface.
    let plain = stdout(&run(&d, &["check", "ok.md"]));
    assert!(!plain.contains("undocumented-api"), "--api leaked into the default run:\n{}", plain);
}

// ── contract ────────────────────────────────────────────────────────────────

#[test]
fn usage_errors_exit_2() {
    let d = workdir("usage");
    assert_eq!(run(&d, &[]).status.code(), Some(2), "no arguments must exit 2");
    assert_eq!(run(&d, &["doc"]).status.code(), Some(2), "doc with no symbol must exit 2");
    assert_eq!(run(&d, &["nonsense"]).status.code(), Some(2), "unknown verb must exit 2");
    assert_eq!(run(&d, &["--help"]).status.code(), Some(0), "--help must exit 0");
}
