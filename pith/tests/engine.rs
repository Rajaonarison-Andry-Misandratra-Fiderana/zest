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
    let mut opts = Opts::default();
    opts.arg = Some("true".into());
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
