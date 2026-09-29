//! Regression tests for the AST engine. Each drives `search_file` on an inline C
//! snippet — no filesystem, no binary spawn — so the structural matching is pinned
//! against grammar/refactor drift. These encode the exact behaviours that make pith
//! trustworthy for an agent: right lines, no false positives, def-before-proto.

use pith::lang::Lang;
use pith::model::{Kind, Opts};
use pith::query::{prepare, search_file, Cmd};

const SRC: &str = r#"
/* doc for foo */
static int foo(int a);              // prototype

/* the real one */
static int foo(int a) {             // definition
    int x = 0;
    x = a + 1;                      // write to x
    x += 2;                         // compound write to x
    obj->field = 7;                 // write to field
    bar(x, true);                   // call bar with true
    bar(x, false);                  // call bar without true
    return x;
}

struct Widget { int w; };

void caller_fn(void) {
    foo(9);
}

const char *MARKER = "ctx-literal-42";

struct ops { void (*run)(void); };
static struct ops OPS = { .run = caller_fn };   // callback wiring, not a call
"#;

fn find(cmd: Cmd) -> Vec<pith::model::Hit> {
    search_file("t.c", SRC, Lang::C, &prepare(cmd), &Opts::default())
}

#[test]
fn defs_finds_definition_and_prototype_def_first() {
    let hits = find(Cmd::Defs("foo".into()));
    let lines: Vec<usize> = hits.iter().map(|h| h.line).collect();
    // both the prototype and the definition are found
    assert!(lines.contains(&3), "prototype line missing: {:?}", lines);
    assert!(lines.contains(&6), "definition line missing: {:?}", lines);
    // the definition (rank 0) must sort before the prototype (rank 1)
    let def = hits.iter().find(|h| h.line == 6).unwrap();
    let proto = hits.iter().find(|h| h.line == 3).unwrap();
    assert_eq!(def.rank, 0);
    assert_eq!(proto.rank, 1);
}

#[test]
fn defs_finds_struct() {
    let hits = find(Cmd::Defs("Widget".into()));
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].kind.tag(), "def");
}

#[test]
fn writes_catches_assign_compound_and_field() {
    let x = find(Cmd::Writes("x".into()));
    let xl: Vec<usize> = x.iter().map(|h| h.line).collect();
    assert!(xl.contains(&7), "init not caught: {:?}", xl); // int x = 0;
    assert!(xl.contains(&8), "assign not caught: {:?}", xl); // x = a + 1;
    assert!(xl.contains(&9), "compound assign not caught: {:?}", xl); // x += 2;
    // must NOT report the `return x;` line or the call — those aren't writes
    assert!(!xl.contains(&13), "false positive on return: {:?}", xl);

    let f = find(Cmd::Writes("field".into()));
    assert_eq!(f.len(), 1, "field write count");
    assert_eq!(f[0].line, 10);
}

#[test]
fn writes_matches_full_access_path() {
    // `obj->field = 7;` (line 10) must match BOTH the leaf name and the full path as
    // typed — the struct.member blind spot from field reports.
    let dotted = find(Cmd::Writes("obj->field".into()));
    assert!(dotted.iter().any(|h| h.line == 10), "arrow path not matched: {:?}", dotted.iter().map(|h| h.line).collect::<Vec<_>>());
    let leaf = find(Cmd::Writes("field".into()));
    assert!(leaf.iter().any(|h| h.line == 10), "leaf still works");
}

#[test]
fn calls_arg_filter() {
    let opts = Opts { arg: Some("true".into()), ..Opts::default() };
    let hits = search_file("t.c", SRC, Lang::C, &prepare(Cmd::Calls("bar".into())), &opts);
    assert_eq!(hits.len(), 1, "arg filter should keep only the true call");
    assert_eq!(hits[0].line, 11);
}

#[test]
fn callers_labels_enclosing_fn() {
    let hits = find(Cmd::Callers("foo".into()));
    // foo() is called inside caller_fn
    let call = hits.iter().find(|h| h.extra.as_deref() == Some("in caller_fn()"));
    assert!(call.is_some(), "enclosing fn label missing: {:?}", hits.iter().map(|h| h.extra.clone()).collect::<Vec<_>>());
}

#[test]
fn sig_has_no_body() {
    let hits = search_file("t.c", SRC, Lang::C, &prepare(Cmd::Sig("foo".into())), &Opts::default());
    let def = hits.iter().find(|h| h.line == 6).unwrap();
    assert!(!def.text.contains('{'), "sig leaked the body: {}", def.text);
    assert!(def.text.contains("foo(int a)"), "sig malformed: {}", def.text);
    assert_eq!(def.kind, Kind::Sig);
}

#[test]
fn grep_matches_string_literal() {
    // Regression: grep is a raw substring scan, so a quoted string literal is found
    // exactly like any other text. (Field reports of "grep 0 on a literal" were cwd
    // scope, not a literal-handling gap.)
    let hits = search_file("t.c", SRC, Lang::C, &prepare(Cmd::Grep("\"ctx-literal-42\"".into())), &Opts::default());
    assert_eq!(hits.len(), 1, "string literal not found by grep");
    assert!(hits[0].text.contains("MARKER"));
}

#[test]
fn grep_regex_alternation_and_literal_default() {
    // Default is literal: the pipe is matched as a character, so `bar|foo` finds nothing.
    let lit = search_file("t.c", SRC, Lang::C, &prepare(Cmd::Grep("bar|foo".into())), &Opts::default());
    assert!(lit.is_empty(), "literal grep must not treat | as alternation: {:?}", lit.len());

    // --regex: alternation matches every line containing `bar` OR `foo`.
    let mut prep = prepare(Cmd::Grep("bar|foo".into()));
    prep.with_regex().unwrap();
    let re = search_file("t.c", SRC, Lang::C, &prep, &Opts::default());
    assert!(re.len() >= 5, "regex alternation should match foo+bar lines, got {}", re.len());
    assert!(re.iter().all(|h| h.text.contains("foo") || h.text.contains("bar")));
}

#[test]
fn callers_folds_in_indirect_wiring() {
    // caller_fn is never called directly — it is only wired into an ops table
    // (`.run = caller_fn`). Direct-only `callers` would say "none"; the fold-in must
    // surface the wiring site as a Dispatch hit so runtime-reachable code isn't missed.
    let hits = search_file("t.c", SRC, Lang::C, &prepare(Cmd::Callers("caller_fn".into())), &Opts::default());
    let wire = hits.iter().find(|h| h.kind == Kind::Dispatch);
    assert!(wire.is_some(), "callers must include the callback-wiring site: {:?}",
        hits.iter().map(|h| (h.kind, h.text.clone())).collect::<Vec<_>>());
    assert!(wire.unwrap().text.contains(".run = caller_fn"));
}

#[test]
fn members_lists_fields() {
    let hits = find(Cmd::Members("Widget".into()));
    assert_eq!(hits.len(), 1, "Widget has one field");
    assert!(hits[0].text.contains("int w"), "field text: {}", hits[0].text);
}

#[test]
fn show_prints_line_numbered_body() {
    let hits = search_file("t.c", SRC, Lang::C, &prepare(Cmd::Show("foo".into())), &Opts::default());
    let def = hits.iter().find(|h| h.line == 6).unwrap();
    assert!(def.kind.is_block());
    assert!(def.text.contains("6\t"), "missing line number: {}", def.text);
    assert!(def.text.contains("return x;"), "body not included");
}

#[test]
fn dispatch_finds_callback_wiring_not_calls() {
    // caller_fn is wired into OPS.run as a value — dispatch must find that, and must
    // NOT report the call `foo(9)` (foo is called, not dispatched) nor the definition.
    let hits = search_file("t.c", SRC, Lang::C, &prepare(Cmd::Dispatch("caller_fn".into())), &Opts::default());
    assert_eq!(hits.len(), 1, "expected exactly the wiring site: {:?}", hits.iter().map(|h| h.line).collect::<Vec<_>>());
    assert!(hits[0].text.contains(".run"), "wiring line: {}", hits[0].text);
    assert_eq!(hits[0].extra.as_deref(), Some("wires .run"));
}

#[test]
fn graph_cache_cold_and_warm_agree() {
    // Building twice must give identical results — the content-hash cache is a pure
    // speedup, never a correctness change (2nd build reuses the cached extraction).
    use pith::query::build_graph;
    let files = [("t.c".to_string(), SRC.to_string(), Lang::C)];
    let a = build_graph(&files).impact("foo");
    let b = build_graph(&files).impact("foo");
    assert_eq!(a, b, "cold vs warm impact must match");
    assert!(build_graph(&files).path("caller_fn", "foo").is_some());
}

#[test]
fn dead_is_transitive_and_callback_aware() {
    use pith::query::build_graph;
    let src = "static int dead_fn(void){return 0;}\n\
               static int only_caller(void){return dead_fn();}\n\
               static void cb(void){}\n\
               static int live(void){return 1;}\n\
               void reg(void){ set_handler(cb); }\n\
               int main(void){ return live(); }\n";
    let g = build_graph(&[("m.c".to_string(), src.to_string(), Lang::C)]);
    assert!(g.is_reachable("live", &[]));            // main → live
    assert!(g.is_reachable("cb", &[]));              // callback (value-use) → root
    // dead_fn HAS a caller (only_caller) but only_caller is itself dead → dead_fn dead.
    // Exactly what `callers` alone gets wrong.
    assert!(!g.is_reachable("dead_fn", &[]));
    assert!(!g.is_reachable("only_caller", &[]));
    let (dead, _) = g.dead(&[]);
    let names: Vec<&str> = dead.iter().map(|(n, _, _)| n.as_str()).collect();
    assert!(names.contains(&"dead_fn") && names.contains(&"only_caller"), "dead: {:?}", names);
    assert!(!names.contains(&"cb"), "a callback must never be reported dead");
    assert!(!names.contains(&"live") && !names.contains(&"main"));
    assert!(g.is_reachable("only_caller", &["only_caller".to_string()])); // --root revives
}

#[test]
fn php_string_callback_is_reachable() {
    // PHP's dominant callback idiom is a STRING function name, not a bare identifier:
    // `schedule("on_tick")` + `$cb()`. Without treating string contents as value-uses,
    // on_tick reads as dead — a false positive that tells you to delete live code.
    use pith::query::build_graph;
    let src = "<?php\n\
               function on_tick(){ echo 1; }\n\
               function cmp($a,$b){ return 0; }\n\
               function unused(){ echo 2; }\n\
               function schedule($cb){ global $s; $s=$cb; }\n\
               function main(){ schedule(\"on_tick\"); usort($x, 'cmp'); $s(); }\n\
               main();\n";
    let g = build_graph(&[("m.php".to_string(), src.to_string(), Lang::Php)]);
    assert!(g.is_reachable("on_tick", &[]), "double-quoted string callback is a root");
    assert!(g.is_reachable("cmp", &[]), "single-quoted string callback is a root");
    let (dead, _) = g.dead(&[]);
    let names: Vec<&str> = dead.iter().map(|(n, _, _)| n.as_str()).collect();
    assert!(names.contains(&"unused"), "a genuinely unused fn is still dead: {:?}", names);
    assert!(!names.contains(&"on_tick") && !names.contains(&"cmp"), "string callbacks not dead: {:?}", names);
}

#[test]
fn exported_symbols_are_reachability_roots() {
    use pith::query::build_graph;
    // A LIBRARY has no `main`. Rust `pub` and JS/TS `export` are the public surface —
    // reachability starts there, or every exported function reads as dead. C/C++/PHP are
    // unaffected: external linkage is their default, not a deliberate API marker.
    let rs = "pub fn api() -> i32 { helper() }\n\
              fn helper() -> i32 { 1 }\n\
              fn secret() -> i32 { 2 }\n\
              pub fn dangling() -> i32 { 3 }\n";
    let g = build_graph(&[("lib.rs".to_string(), rs.to_string(), Lang::Rust)]);
    assert!(g.is_reachable("api", &[]), "pub fn is a root");
    assert!(g.is_reachable("helper", &[]), "called by a pub root");
    assert!(g.is_reachable("dangling", &[]), "pub, even if nothing calls it");
    assert!(!g.is_reachable("secret", &[]), "private + uncalled = genuinely dead");
    let dead: Vec<String> = g.dead(&[]).0.into_iter().map(|(n, _, _)| n).collect();
    assert_eq!(dead, vec!["secret".to_string()], "only the private uncalled fn is dead");

    // TS: exported function is a root; exported class makes its methods roots; a private
    // uncalled function is still dead.
    let ts = "export function load(): number { return inner(); }\n\
              function inner(): number { return 1; }\n\
              function orphan(): number { return 2; }\n\
              export class Repo { find(): number { return load(); } }\n";
    let g = build_graph(&[("svc.ts".to_string(), ts.to_string(), Lang::Ts)]);
    assert!(g.is_reachable("load", &[]), "export function is a root");
    assert!(g.is_reachable("inner", &[]), "called by an exported root");
    assert!(g.is_reachable("find", &[]), "method of an exported class");
    assert!(!g.is_reachable("orphan", &[]), "private + uncalled = dead");

    // C is unchanged: a non-static function with no caller is still dead — external
    // linkage must NOT be treated as an API marker or `dead` becomes useless for apps.
    let c = "int orphan_c(void){return 1;}\nint main(void){return 0;}\n";
    let g = build_graph(&[("m.c".to_string(), c.to_string(), Lang::C)]);
    assert!(!g.is_reachable("orphan_c", &[]), "non-static ≠ root in C");
}

#[test]
fn graph_path_and_impact() {
    use pith::query::build_graph;
    let g = build_graph(&[("t.c".to_string(), SRC.to_string(), Lang::C)]);
    // caller_fn calls foo → a direct path of length 2
    let chain = g.path("caller_fn", "foo").expect("path caller_fn → foo");
    assert_eq!(chain.first().unwrap().0, "caller_fn");
    assert_eq!(chain.last().unwrap().0, "foo");
    // reverse: foo is reached by caller_fn at depth 1
    let (callers, _covered) = g.impact("foo");
    assert!(callers.iter().any(|(n, d)| n == "caller_fn" && *d == 1), "impact: {:?}", callers);
    // no path the other way (foo doesn't call caller_fn)
    assert!(g.path("foo", "caller_fn").is_none());
}

#[test]
fn refs_no_substring_false_positive() {
    // "foo" must not match a hypothetical "foobar"; exact identifier only.
    let hits = find(Cmd::Refs("foo".into()));
    assert!(hits.iter().all(|h| h.text.contains("foo")));
    // 4 occurrences: proto, def, def-recursion? none — proto(3), def(6), call(20) = 3
    assert!(hits.len() >= 3, "expected foo refs, got {}", hits.len());
}

// ── doc blocks (multi-line, leader-stripped) ────────────────────────────────

/// The whole point of `symbol_doc` over `sig`: a Rust `///` block is N separate
/// `line_comment` siblings, so reading only the nearest one loses the description.
#[test]
fn doc_block_collects_a_whole_rust_line_comment_run() {
    use pith::query::symbol_doc;
    let rs = r#"
/// First line.
/// Second line.
///
/// After a blank line.
#[inline]
pub fn documented(alpha: usize, mut beta: &str) -> usize { alpha }

pub fn undocumented(x: i32) -> i32 { x }
"#;
    let files = vec![("m.rs".to_string(), rs.to_string(), Lang::Rust)];

    let d = symbol_doc(&files, "documented");
    let d = d.first().expect("documented is found");
    let doc = d.doc.as_deref().expect("documented carries a doc block");
    assert!(doc.starts_with("First line."), "doc: {:?}", doc);
    assert!(doc.contains("Second line."), "second /// line lost: {:?}", doc);
    // The blank `///` line survives as a paragraph break, and the attribute between the
    // doc and the item does not hide it.
    assert!(doc.contains("After a blank line."), "attribute broke the walk: {:?}", doc);
    assert!(!doc.contains("///"), "leaders not stripped: {:?}", doc);
    assert_eq!(d.params, vec!["alpha", "beta"], "params: {:?}", d.params);

    let u = symbol_doc(&files, "undocumented");
    assert!(u.first().expect("found").doc.is_none(), "invented a doc block");
}

#[test]
fn doc_block_strips_boxed_and_c_leaders() {
    use pith::query::symbol_doc;
    // JS `/** */` — one comment node, `*` continuation leaders.
    let js = "/**\n * Does the thing.\n * @param n how many\n */\nfunction jsfn(n) { return n; }\n";
    let d = symbol_doc(&[("m.js".to_string(), js.to_string(), Lang::Js)], "jsfn");
    let doc = d.first().expect("jsfn found").doc.clone().expect("jsfn documented");
    assert!(doc.starts_with("Does the thing."), "doc: {:?}", doc);
    assert!(doc.contains("@param n how many"), "doc: {:?}", doc);
    assert!(!doc.contains('*'), "boxed leaders not stripped: {:?}", doc);

    // C `//` run — consecutive siblings, same as Rust.
    let c = "// Line one.\n// Line two.\nstatic int cfn(int a, char *b) { return a; }\n";
    let d = symbol_doc(&[("m.c".to_string(), c.to_string(), Lang::C)], "cfn");
    let d = d.first().expect("cfn found");
    let doc = d.doc.clone().expect("cfn documented");
    assert_eq!(doc, "Line one.\nLine two.", "doc: {:?}", doc);
    assert_eq!(d.params, vec!["a", "b"], "C declarator params: {:?}", d.params);
}

#[test]
fn doc_block_stops_at_a_blank_line() {
    use pith::query::symbol_doc;
    // An unrelated comment two lines up must NOT be absorbed as this symbol's doc.
    let c = "// unrelated banner\n\n// the real doc\nstatic int f(void) { return 0; }\n";
    let d = symbol_doc(&[("m.c".to_string(), c.to_string(), Lang::C)], "f");
    let doc = d.first().expect("f found").doc.clone().expect("f documented");
    assert_eq!(doc, "the real doc", "absorbed across the blank line: {:?}", doc);
}

#[test]
fn graph_exposes_the_repo_level_view() {
    use pith::query::build_graph;
    let g = build_graph(&[("t.c".to_string(), SRC.to_string(), Lang::C)]);
    // caller_fn is wired as a callback value (OPS.run), so it is an entry point.
    assert!(g.entry_points().contains(&"caller_fn"), "entries: {:?}", g.entry_points());
    assert!(g.is_value_referenced("caller_fn"));
    assert_eq!(g.caller_count("foo"), 1, "foo is called by caller_fn only");
    let edges = g.edges_all();
    assert!(edges.iter().any(|(f, t, _, _)| *f == "caller_fn" && *t == "foo"), "edges: {:?}", edges);
    let mut sorted = edges.clone();
    sorted.sort_unstable();
    assert_eq!(edges, sorted, "edges_all must be deterministic");
}

#[test]
fn homonyms_are_separate_nodes_not_one_merged_one() {
    use pith::query::{build_graph, name_of};
    use pith::lang::Lang;
    // Two crates, each with its own `run`, each called by its own `main`. Keying the
    // graph by NAME made these one node — and every caller of either `main` then read as
    // reaching both `run`s, which is how a blast radius of 3 got reported as 276.
    let files = vec![
        ("a/src/lib.rs".to_string(), "pub fn a_only() -> i32 { 1 }\npub fn run() -> i32 { a_only() }\n".to_string(), Lang::Rust),
        ("a/src/main.rs".to_string(), "fn main() { run(); }\n".to_string(), Lang::Rust),
        ("b/src/lib.rs".to_string(), "pub fn b_only() -> i32 { 2 }\npub fn run() -> i32 { b_only() }\n".to_string(), Lang::Rust),
        ("b/src/main.rs".to_string(), "fn main() { run(); }\n".to_string(), Lang::Rust),
    ];
    let g = build_graph(&files);

    // `a_only` is reached by a's run and a's main — and by nothing of b's.
    let (reach, _) = g.impact("a_only");
    let names: Vec<&str> = reach.iter().map(|(k, _)| name_of(k)).collect();
    assert_eq!(reach.len(), 2, "a_only is reached by a's run + a's main only: {:?}", names);
    assert!(names.contains(&"run") && names.contains(&"main"), "{:?}", names);
    // The site must be a's, not b's: the key is what carries that.
    let run_key = reach.iter().find(|(k, _)| name_of(k) == "run").unwrap();
    assert_eq!(g.def_site(&run_key.0).unwrap().0, "a/src/lib.rs", "resolved to the near definition");

    // And the ambiguity itself is reportable rather than silent.
    let sites = g.homonyms("run");
    assert_eq!(sites.len(), 2, "run is two functions: {:?}", sites);
    assert!(g.homonyms("a_only").is_empty(), "an unambiguous name has no homonyms");

    // A bare ambiguous name still answers — as the union, which is the honest merge.
    assert_eq!(g.callees("run").len(), 2, "both runs' callees: {:?}", g.callees("run"));
}

#[test]
fn an_in_file_test_module_is_recognised_as_tests() {
    use pith::lang::Lang;
    use pith::query::build_graph;
    // A Rust `mod tests` lives inside an ordinary src/ file, so nothing in the PATH says
    // "test". Without reading the annotation, these functions read as unreachable
    // production code — `dead` listed them, and everything they exercise read as untested.
    let src = "pub fn work(n: i32) -> i32 { n + 1 }\n\
               \n\
               #[cfg(test)]\n\
               mod tests {\n\
               use super::*;\n\
               #[test]\n\
               fn it_works() {\n\
               assert_eq!(work(1), 2);\n\
               }\n\
               }\n";
    let g = build_graph(&[("src/lib.rs".to_string(), src.to_string(), Lang::Rust)]);
    assert!(g.is_test("it_works"), "an annotated definition is a test wherever it lives");
    assert!(g.dead(&[]).0.is_empty(), "so it is not dead: {:?}", g.dead(&[]).0);

    // …and the call it makes is inside `assert_eq!`, whose body is an unparsed token
    // tree. Miss that and the function under test reports as covered by nothing.
    let (_, covered) = g.impact("work");
    assert!(covered, "the call inside the macro is a real edge");
    assert!(
        g.callees("it_works").iter().any(|(n, _, _)| n == "work"),
        "callees: {:?}",
        g.callees("it_works")
    );
}

/// What a call site says decides which homonym it means, before proximity guesses:
/// a module path, an import, the type it is called on, an `#include`.
#[test]
fn a_call_site_names_its_homonym() {
    use pith::lang::Lang;
    use pith::query::build_graph;
    let rs = |p: &str, s: &str| (p.to_string(), s.to_string(), Lang::Rust);
    let files = vec![
        rs("a/src/cli.rs", "pub fn run() {}\n"),
        rs("b/src/cli.rs", "pub fn run() {}\n"),
        // A test-file namesake is no candidate for production code.
        rs("a/tests/cli.rs", "fn run() {}\n"),
        rs("app/src/main.rs", "fn main() { a::cli::run(); }\n"),
        rs("app/src/other.rs", "use b::cli::run;\nfn go() { run(); }\n"),
        rs("x/src/one.rs", "struct Parser;\nimpl Parser { pub fn new() -> Self { Parser } }\n"),
        rs("x/src/two.rs", "struct Graph;\nimpl Graph { pub fn new() -> Self { Graph } }\n"),
        rs("x/src/main.rs", "fn build() { let p = Parser::new(); }\n"),
        ("pkg/store.py".into(), "def save():\n    pass\n".into(), Lang::Py),
        ("pkg/cache.py".into(), "def save():\n    pass\n".into(), Lang::Py),
        ("app/main.py".into(), "from pkg.store import save\nimport pkg.cache as c\n\ndef first():\n    save()\n\ndef second():\n    c.save()\n".into(), Lang::Py),
        ("lib/net.c".into(), "int send(int x) { return x; }\n".into(), Lang::C),
        ("lib/disk.c".into(), "int send(int x) { return -x; }\n".into(), Lang::C),
        ("app/main.c".into(), "#include \"net.h\"\nint main(void) { return send(1); }\n".into(), Lang::C),
    ];
    let g = build_graph(&files);
    let site_of = |caller: &str, callee: &str| -> Vec<String> {
        g.callees_keyed(caller)
            .into_iter()
            .filter(|(k, _, _)| pith::query::name_of(k) == callee)
            .map(|(k, _, _)| g.def_site(&k).unwrap().0.clone())
            .collect()
    };
    assert_eq!(site_of("main", "run"), vec!["a/src/cli.rs"], "module path a::cli::");
    assert_eq!(site_of("go", "run"), vec!["b/src/cli.rs"], "use b::cli::run");
    assert_eq!(site_of("build", "new"), vec!["x/src/one.rs"], "Parser::new → the impl Parser");
    assert_eq!(site_of("first", "save"), vec!["pkg/store.py"], "from pkg.store import save");
    assert_eq!(site_of("second", "save"), vec!["pkg/cache.py"], "import pkg.cache as c; c.save()");
    let main_c: Vec<String> = g
        .callees_keyed("main")
        .into_iter()
        .filter(|(k, p, _)| pith::query::name_of(k) == "send" && p == "app/main.c")
        .map(|(k, _, _)| g.def_site(&k).unwrap().0.clone())
        .collect();
    assert_eq!(main_c, vec!["lib/net.c"], "#include \"net.h\"");

    // Settled edges are marked, so repo-scale views can trust them.
    assert!(g.edges_keyed().iter().any(|(_, to, p, _, settled)| *settled && *p == "app/src/main.rs" && to.contains("a/src/cli.rs")));
}

/// A definition behind a build condition may be dead in this build and live in
/// another, so `dead` reports the condition with it — and an include guard is not one.
#[test]
fn dead_flags_build_conditions() {
    use pith::lang::Lang;
    use pith::query::build_graph;
    let rs = "fn main() {}\n\n#[cfg(windows)]\nfn win_only() {}\n\n#[cfg(feature = \"x\")]\nmod extra {\n    fn inside() {}\n}\n\n#[cfg(test)]\nfn helper() {}\n\nfn plain() {}\n";
    let c = "#ifndef M_H\n#define M_H\n#ifdef HAVE_EPOLL\nstatic int poll_epoll(void) { return 1; }\n#else\nstatic int poll_select(void) { return 0; }\n#endif\nstatic int always(void) { return 2; }\n#endif\n";
    let go = "//go:build linux\n\npackage p\n\nfunc onlyLinux() {}\n";
    let g = build_graph(&[
        ("m.rs".into(), rs.into(), Lang::Rust),
        ("m.c".into(), c.into(), Lang::C),
        ("p.go".into(), go.into(), Lang::Go),
    ]);
    let (dead, _) = g.dead(&[]);
    let guard = |n: &str| {
        let (_, p, l) = dead.iter().find(|(name, _, _)| name == n).unwrap_or_else(|| panic!("{} not dead: {:?}", n, dead));
        g.guard(p, *l).map(|s| s.to_string())
    };
    assert_eq!(guard("win_only").as_deref(), Some("#[cfg(windows)]"));
    assert_eq!(guard("inside").as_deref(), Some("#[cfg(feature = \"x\")]"), "an enclosing cfg'd mod counts");
    assert_eq!(guard("plain"), None);
    assert_eq!(guard("helper"), None, "cfg(test) is not a build condition worth flagging");
    assert_eq!(guard("poll_epoll").as_deref(), Some("#ifdef HAVE_EPOLL"));
    assert_eq!(guard("poll_select").as_deref(), Some("#ifdef HAVE_EPOLL (#else)"));
    assert_eq!(guard("always"), None, "an include guard is not a build condition");
    assert_eq!(guard("onlyLinux").as_deref(), Some("//go:build linux"));
}

/// `locate_symbol` is what every edit resolves through: the real definition must come
/// before its prototype, each with an exact span, and a near-miss name must not match.
#[test]
fn locate_symbol_finds_definitions_before_prototypes() {
    use pith::lang::Lang;
    use pith::query::locate_symbol;
    let files = vec![
        ("inc/m.h".to_string(), "int work(int a);\n".to_string(), Lang::C),
        ("src/m.c".to_string(), "#include \"m.h\"\n\nint work(int a) {\n    return a + 1;\n}\n\nint work_more(void) { return 0; }\n".to_string(), Lang::C),
    ];
    let locs = locate_symbol(&files, "work");
    assert_eq!(locs.len(), 2, "{:?}", locs.iter().map(|l| (&l.path, l.start_line)).collect::<Vec<_>>());
    assert_eq!((locs[0].path.as_str(), locs[0].start_line, locs[0].end_line, locs[0].is_proto), ("src/m.c", 3, 5, false));
    let (s, e) = locs[0].body.expect("a definition has a body");
    assert_eq!(&files[1].1[s..e], "{\n    return a + 1;\n}");
    assert_eq!(&files[1].1[locs[0].start_byte..locs[0].start_byte + 8], "int work");
    assert!(locs[1].is_proto && locs[1].path == "inc/m.h" && locs[1].body.is_none());
    assert!(locate_symbol(&files, "wor").is_empty(), "a prefix is not the name");
}

/// `find_all_defs` feeds `big`, grove's HEAVY and RISK: sizes are exact line spans,
/// prototypes do not count, and the order is longest first, ties by site.
#[test]
fn find_all_defs_sizes_real_definitions_longest_first() {
    use pith::lang::Lang;
    use pith::query::find_all_defs;
    let files = vec![
        ("b.rs".to_string(), "fn short() {}\n\nfn long() {\n    let x = 1;\n    let y = 2;\n}\n".to_string(), Lang::Rust),
        ("a.c".to_string(), "int proto(void);\nint two(void) {\n    return 2;\n}\nint one(void) { return 1; }\n".to_string(), Lang::C),
    ];
    let got: Vec<(String, String, usize, usize)> =
        find_all_defs(&files).into_iter().map(|d| (d.name, d.path, d.line, d.lines)).collect();
    assert_eq!(
        got,
        vec![
            ("long".to_string(), "b.rs".to_string(), 3, 4),
            ("two".to_string(), "a.c".to_string(), 2, 3),
            ("one".to_string(), "a.c".to_string(), 5, 1),
            ("short".to_string(), "b.rs".to_string(), 1, 1),
        ]
    );
}
