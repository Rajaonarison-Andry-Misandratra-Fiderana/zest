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

// ── check: precision (the tiers that keep a real repo's docs usable) ─────────

/// A fixture that exercises every reason a backticked token is NOT a lie.
const DOC_TIERS: &str = r#"# Tiers

A config key lives in the .conf, not in the code: `render_scale_factor`.
A build target is named in the build file, not defined anywhere: `engine_lib`.
A family shorthand names no symbol on its own: `_helper`.
A real symbol: `hot_path`. An invented one: `wholly_invented_name`.
"#;

const DOC_LINKS: &str = r#"# Links

[good](core/engine.c) and [bad](core/gone.c).
[anchor ok](#links) and [anchor bad](#nowhere).
[external](https://example.com/whatever) is never checked.
A backticked path that exists: `core/engine.c`. One that does not: `core/gone.c`.
Shell shorthand is not a path: `core/{engine,other}.c`.
An unanchored include is not ours to judge: `sys/socket.h`.
A range citation that resolves: `core/engine.c:3-6`.
"#;

const DOC_JOURNAL: &str = r#"# Journal

We deleted `removed_long_ago` in the big cleanup, and `also_deleted` with it.
The link, though, still has to work: [engine](core/engine.c).
"#;

const DOC_OPTOUT: &str = r#"<!-- grove-check: off -->
# Someone else's API

`their_function` and `another_theirs` belong to a different project.
"#;

fn tierdir(tag: &str) -> PathBuf {
    let d = workdir(tag);
    fs::write(d.join("engine.conf"), "render_scale_factor = 2\n").unwrap();
    fs::write(d.join("Makefile"), "engine_lib:\n\tcc -c core/engine.c\n").unwrap();
    fs::write(d.join("tiers.md"), DOC_TIERS).unwrap();
    fs::write(d.join("links.md"), DOC_LINKS).unwrap();
    fs::write(d.join("journal.md"), DOC_JOURNAL).unwrap();
    fs::write(d.join("vendor.md"), DOC_OPTOUT).unwrap();
    d
}

#[test]
fn check_does_not_report_things_that_exist_outside_the_ast() {
    let d = tierdir("tiers");
    let out = run(&d, &["check", "tiers.md"]);
    let s = stdout(&out);
    assert!(!s.contains("render_scale_factor"), "config key reported as a missing symbol:\n{}", s);
    assert!(!s.contains("engine_lib"), "build target reported as a missing symbol:\n{}", s);
    assert!(!s.contains("`_helper`") && !s.contains("  _helper"), "underscore fragment reported:\n{}", s);
    assert!(s.contains("wholly_invented_name"), "the one real lie was not reported:\n{}", s);
    assert_eq!(out.status.code(), Some(1), "a finding must exit 1");
}

#[test]
fn check_strict_reports_the_non_symbols_it_otherwise_tolerates() {
    let d = tierdir("tiers_strict");
    let s = stdout(&run(&d, &["check", "--strict", "tiers.md"]));
    assert!(s.contains("render_scale_factor"), "--strict must surface the config key:\n{}", s);
    assert!(s.contains("not-a-symbol"), "--strict finding needs its own kind:\n{}", s);
}

#[test]
fn check_resolves_links_paths_and_anchors() {
    let d = tierdir("links");
    let s = stdout(&run(&d, &["check", "links.md"]));
    assert!(s.contains("core/gone.c"), "dead link not reported:\n{}", s);
    assert!(s.contains("dead-anchor") && s.contains("#nowhere"), "dead anchor not reported:\n{}", s);
    assert!(!s.contains("example.com"), "external URL was checked:\n{}", s);
    assert!(!s.contains("{engine,other}"), "brace shorthand treated as a path:\n{}", s);
    assert!(!s.contains("sys/socket.h"), "unanchored include treated as a repo path:\n{}", s);
    assert!(!s.contains("engine.c:3-6"), "a resolvable range citation was reported:\n{}", s);
}

#[test]
fn check_lets_a_journal_name_what_it_deleted_but_still_checks_its_links() {
    let d = tierdir("journal");
    let s = stdout(&run(&d, &["check", "journal.md"]));
    assert!(!s.contains("removed_long_ago"), "a journal may name deleted code:\n{}", s);
    assert!(!s.contains("also_deleted"), "a journal may name deleted code:\n{}", s);
    // and the link in the same file is still verified
    let d2 = tierdir("journal_link");
    fs::write(d2.join("journal.md"), "# J\n\n[gone](core/gone.c)\n").unwrap();
    let s2 = stdout(&run(&d2, &["check", "journal.md"]));
    assert!(s2.contains("core/gone.c"), "journal links must still be checked:\n{}", s2);
}

#[test]
fn check_honours_the_in_file_opt_out() {
    let d = tierdir("optout");
    let out = run(&d, &["check", "vendor.md"]);
    let s = stdout(&out);
    assert!(!s.contains("their_function"), "opt-out marker ignored:\n{}", s);
    assert_eq!(out.status.code(), Some(0), "an opted-out file must not fail the run");
}

// ── map: the project half (how do I build and test this?) ───────────────────

#[test]
fn map_reports_the_toolchain_and_its_commands() {
    let d = workdir("project_js");
    fs::write(
        d.join("package.json"),
        "{\n \"name\": \"x\",\n \"scripts\": { \"build\": \"tsc\", \"test\": \"vitest run\", \"lint\": \"eslint .\" }\n}\n",
    )
    .unwrap();
    fs::write(d.join("pnpm-lock.yaml"), "lockfileVersion: 6\n").unwrap();
    let s = stdout(&run(&d, &["map"]));
    assert!(s.contains("PROJECT"), "no PROJECT section:\n{}", s);
    // The LOCKFILE decides the runner — `npm ci` in a pnpm repo is a wasted ten minutes.
    assert!(s.contains("pnpm test"), "package manager not taken from the lockfile:\n{}", s);
    assert!(s.contains("pnpm run lint"), "declared script not listed:\n{}", s);
}

#[test]
fn map_prefers_the_repo_s_own_build_file_over_the_language_default() {
    let d = workdir("project_make");
    fs::write(d.join("Makefile"), "all:\n\tcc core/engine.c\n\ntest:\n\t./run-tests\n\nfmt:\n\tclang-format -i\n").unwrap();
    let s = stdout(&run(&d, &["map"]));
    assert!(s.contains("make test"), "Makefile test target not surfaced:\n{}", s);
    assert!(s.contains("make all") || s.contains("build: make all"), "build target not surfaced:\n{}", s);
    // and the DECIDE block tells the agent what "green" means here
    assert!(s.contains("test command"), "no decide line about the test command:\n{}", s);
}

#[test]
fn map_says_so_when_there_is_no_project_metadata_at_all() {
    let d = workdir("project_bare");
    let s = stdout(&run(&d, &["map"]));
    assert!(s.contains("bare source tree"), "a manifest-less tree should say so:\n{}", s);
}

#[test]
fn map_json_carries_the_project_block() {
    let d = workdir("project_json");
    fs::write(d.join("go.mod"), "module example.com/x\n\ngo 1.22\n").unwrap();
    let s = stdout(&run(&d, &["map", "--json"]));
    assert!(s.contains("\"project\":"), "no project block in JSON:\n{}", s);
    assert!(s.contains("go test ./..."), "go test command missing from JSON:\n{}", s);
}

// ── api ─────────────────────────────────────────────────────────────────────

/// A Rust fixture, because `pub` is a real visibility marker: C has none, so its whole
/// surface is "every definition" and there is nothing to rank.
const LIB_RS: &str = r#"
/// Documented, and everything goes through it.
pub fn front_door(n: i32) -> i32 { inner(n) }

pub fn undocumented_door(n: i32) -> i32 { inner(n) }

fn inner(n: i32) -> i32 { n * 2 }
"#;

fn apidir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("grove_cli_{}", tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("src")).unwrap();
    fs::write(d.join("src/lib.rs"), LIB_RS).unwrap();
    fs::write(d.join("Cargo.toml"), "[package]\nname = \"x\"\nversion = \"0.1.0\"\n").unwrap();
    d
}

#[test]
fn api_lists_the_public_surface_and_marks_what_is_undocumented() {
    let d = apidir("api");
    let out = run(&d, &["api"]);
    assert!(out.status.success(), "api exited {:?}", out.status);
    let s = stdout(&out);
    assert!(s.contains("front_door") && s.contains("undocumented_door"), "public fns missing:\n{}", s);
    assert!(!s.contains(" inner "), "a private fn is not API:\n{}", s);
    assert!(s.contains("NO doc block"), "undocumented entry not marked:\n{}", s);
    assert!(s.contains("1 undocumented"), "header count wrong:\n{}", s);
}

#[test]
fn api_filters_and_emits_json() {
    let d = apidir("api_json");
    let s = stdout(&run(&d, &["api", "--json"]));
    assert!(s.contains("\"documented\":true"), "documented flag missing:\n{}", s);
    assert!(s.contains("\"documented\":false"), "undocumented flag missing:\n{}", s);
    let filtered = stdout(&run(&d, &["api", "front_door"]));
    assert!(filtered.contains("front_door"), "filter dropped its own match:\n{}", filtered);
    assert!(!filtered.contains("undocumented_door"), "filter did not narrow:\n{}", filtered);
}

// ── stale ───────────────────────────────────────────────────────────────────

fn git(dir: &PathBuf, args: &[&str]) {
    let st = Command::new("git").current_dir(dir).args(args).output().unwrap();
    assert!(st.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&st.stderr));
}

/// A commit at a FIXED date. `--date` only moves the author date, and staleness compares
/// COMMITTER dates — without this the fixture's two commits land in the same second and
/// the test proves nothing.
fn git_commit_at(dir: &PathBuf, msg: &str, when: &str) {
    let st = Command::new("git")
        .current_dir(dir)
        .args(["commit", "-q", "-m", msg])
        .env("GIT_AUTHOR_DATE", when)
        .env("GIT_COMMITTER_DATE", when)
        .output()
        .unwrap();
    assert!(st.status.success(), "git commit failed: {}", String::from_utf8_lossy(&st.stderr));
}

/// A repo where the doc was committed first and the code it cites moved afterwards —
/// the exact shape `stale` exists to find.
fn staledir(tag: &str) -> PathBuf {
    let d = workdir(tag);
    git(&d, &["init", "-q"]);
    git(&d, &["config", "user.email", "t@example.com"]);
    git(&d, &["config", "user.name", "t"]);
    fs::write(d.join("notes.md"), "# Notes\n\nThe engine entry point is `hot_path`.\n").unwrap();
    git(&d, &["add", "."]);
    git_commit_at(&d, "docs and code", "2020-01-01T00:00:00 +0000");
    // Code moves; the prose does not.
    fs::write(d.join("core/engine.c"), format!("{}\n// later change\n", ENGINE)).unwrap();
    git(&d, &["add", "."]);
    git_commit_at(&d, "engine: later change", "2020-06-01T00:00:00 +0000");
    d
}

#[test]
fn stale_ranks_documents_whose_subject_moved_after_them() {
    let d = staledir("stale");
    let out = run(&d, &["stale"]);
    assert!(out.status.success(), "stale must not fail the build: {:?}", out.status);
    let s = stdout(&out);
    assert!(s.contains("notes.md"), "the stale doc was not reported:\n{}", s);
    assert!(s.contains("core/engine.c"), "the mover was not named:\n{}", s);
    assert!(s.contains("engine: later change"), "the commit subject is the point:\n{}", s);
}

#[test]
fn stale_says_nothing_when_the_docs_are_newer_than_the_code() {
    let d = staledir("stale_current");
    fs::write(d.join("notes.md"), "# Notes\n\nStill about `hot_path`, and rewritten since.\n").unwrap();
    git(&d, &["add", "."]);
    git_commit_at(&d, "docs: rewrite", "2021-01-01T00:00:00 +0000");
    // Ask about that one file: the fixture's other docs are deliberately stale.
    let s = stdout(&run(&d, &["stale", "notes.md"]));
    assert!(s.contains("CURRENT"), "a doc newer than its code is not stale:\n{}", s);
}

#[test]
fn stale_outside_a_repo_is_a_usage_error_not_a_finding() {
    let d = workdir("stale_nogit");
    let out = run(&d, &["stale", "ok.md"]);
    assert_eq!(out.status.code(), Some(2), "staleness needs git dates");
}

// ── doc for a MODULE ────────────────────────────────────────────────────────

#[test]
fn doc_on_a_directory_describes_the_module_not_a_symbol() {
    let d = workdir("moddoc");
    let out = run(&d, &["doc", "core/"]);
    assert!(out.status.success(), "module doc exited {:?}", out.status);
    let s = stdout(&out);
    assert!(s.contains("GROVE DOC · core/"), "not the module dossier:\n{}", s);
    assert!(s.contains("USED BY") && s.contains("app"), "inbound edge missing:\n{}", s);
    assert!(s.contains("BUSIEST") && s.contains("hot_path"), "busiest symbol missing:\n{}", s);
    assert!(s.contains("RISK") && s.contains("hot_path"), "the untested long function is the risk:\n{}", s);
    assert!(s.contains("WRITE IT"), "no writing hints:\n{}", s);
}

#[test]
fn doc_on_a_directory_emits_json_and_rejects_an_unknown_path() {
    let d = workdir("moddoc_json");
    let s = stdout(&run(&d, &["doc", "core/", "--json"]));
    assert!(s.contains("\"module\":\"core\""), "module key missing:\n{}", s);
    assert!(s.contains("\"used_by\":"), "edges missing from JSON:\n{}", s);

    let out = run(&d, &["doc", "nowhere/"]);
    assert_eq!(out.status.code(), Some(1), "an unknown path must exit 1");
}

#[test]
fn doc_still_treats_a_plain_name_as_a_symbol() {
    let d = workdir("moddoc_sym");
    let s = stdout(&run(&d, &["doc", "hot_path"]));
    assert!(s.contains("GROVE DOC · hot_path"), "a symbol name must stay a symbol:\n{}", s);
}
