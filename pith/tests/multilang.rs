//! Per-language regression tests for JS / TS / PHP. Each drives the engine directly on
//! an inline snippet with the right `Lang`, pinning the query packs against grammar
//! drift. C has its own suite in engine.rs.

use pith::lang::Lang;
use pith::model::Opts;
use pith::query::{build_graph, prepare, search_file, Cmd};

fn find(lang: Lang, file: &str, src: &str, cmd: Cmd) -> Vec<pith::model::Hit> {
    search_file(file, src, lang, &prepare(cmd), &Opts::default())
}
fn lines(hits: &[pith::model::Hit]) -> Vec<usize> {
    hits.iter().map(|h| h.line).collect()
}

// ── JavaScript ─────────────────────────────────────────────────────────────

const JS: &str = r#"
function foo(a) {
    let x = 0;
    x = a;
    obj.count = 1;
    x++;
    bar(x);
}
const handler = () => { foo(9); };
class Widget {
    render() { draw(); }
    name = "w";
}
el.addEventListener('click', handler);
"#;

#[test]
fn js_defs_function_arrow_class() {
    assert!(!find(Lang::Js, "a.js", JS, Cmd::Defs("foo".into())).is_empty(), "function decl");
    assert!(!find(Lang::Js, "a.js", JS, Cmd::Defs("handler".into())).is_empty(), "arrow assigned to const");
    assert!(!find(Lang::Js, "a.js", JS, Cmd::Defs("Widget".into())).is_empty(), "class");
    assert!(!find(Lang::Js, "a.js", JS, Cmd::Defs("render".into())).is_empty(), "method");
}

#[test]
fn js_writes_var_and_member() {
    let x = find(Lang::Js, "a.js", JS, Cmd::Writes("x".into()));
    assert!(lines(&x).contains(&3), "let x = 0"); // init
    assert!(lines(&x).contains(&4), "x = a");     // assign
    assert!(lines(&x).contains(&6), "x++");       // update
    let m = find(Lang::Js, "a.js", JS, Cmd::Writes("obj.count".into()));
    assert_eq!(lines(&m), vec![5], "member write by full path");
    // leaf also matches
    assert!(lines(&find(Lang::Js, "a.js", JS, Cmd::Writes("count".into()))).contains(&5));
}

#[test]
fn js_callers_resolves_anonymous_arrow_name() {
    let c = find(Lang::Js, "a.js", JS, Cmd::Callers("foo".into()));
    assert!(c.iter().any(|h| h.extra.as_deref() == Some("in handler()")), "arrow name: {:?}", c.iter().map(|h| h.extra.clone()).collect::<Vec<_>>());
}

#[test]
fn js_dispatch_finds_event_handler_wiring() {
    // handler is passed to addEventListener as a value, not called.
    let d = find(Lang::Js, "a.js", JS, Cmd::Dispatch("handler".into()));
    assert!(lines(&d).contains(&14), "addEventListener wiring: {:?}", lines(&d));
    // not the definition line (const handler = …)
    assert!(!lines(&d).contains(&9));
}

#[test]
fn js_members_lists_class_body() {
    let m = find(Lang::Js, "a.js", JS, Cmd::Members("Widget".into()));
    assert!(lines(&m).contains(&11), "render method"); // render() { draw(); }
    assert!(lines(&m).contains(&12), "name field");    // name = "w"
}

#[test]
fn js_graph_path_through_method_call() {
    let g = build_graph(&[("a.js".to_string(), JS.to_string(), Lang::Js)]);
    // handler → foo (direct call inside the arrow)
    assert!(g.path("handler", "foo").is_some(), "handler → foo");
    let (impact, _) = g.impact("foo");
    assert!(impact.iter().any(|(n, _)| n == "handler"));
}

// ── TypeScript ─────────────────────────────────────────────────────────────

const TS: &str = r#"
interface User { id: number; login(): void; }
type Id = number;
enum Color { Red }
function auth(u: User): void {
    this.token = u.id;
    validate(u);
}
class Service {
    private cache = 0;
    run() { auth(this.x); }
}
"#;

#[test]
fn ts_defs_interface_type_enum_class() {
    for name in ["User", "Id", "Color", "auth", "Service", "run"] {
        assert!(!find(Lang::Ts, "a.ts", TS, Cmd::Defs(name.into())).is_empty(), "def {}", name);
    }
}

#[test]
fn ts_writes_this_member() {
    let w = find(Lang::Ts, "a.ts", TS, Cmd::Writes("this.token".into()));
    assert!(lines(&w).contains(&6), "this.token = …: {:?}", lines(&w));
}

#[test]
fn ts_sig_has_no_body() {
    let s = find(Lang::Ts, "a.ts", TS, Cmd::Sig("auth".into()));
    assert!(s.iter().any(|h| h.text.contains("auth(u: User)") && !h.text.contains('{')), "sig: {:?}", s.iter().map(|h| h.text.clone()).collect::<Vec<_>>());
}

#[test]
fn ts_members_interface_and_class() {
    assert!(!find(Lang::Ts, "a.ts", TS, Cmd::Members("User".into())).is_empty(), "interface members");
    assert!(!find(Lang::Ts, "a.ts", TS, Cmd::Members("Service".into())).is_empty(), "class members");
}

// ── PHP ────────────────────────────────────────────────────────────────────

const PHP: &str = r#"<?php
function greet($name) {
    $msg = "hi";
    $this->last = $name;
    send($msg);
}
class Mailer {
    public $from = "x";
    function deliver() { greet("a"); }
}
$cb = greet;
call_user_func($cb);
"#;

#[test]
fn php_defs_function_and_class() {
    assert!(!find(Lang::Php, "a.php", PHP, Cmd::Defs("greet".into())).is_empty(), "function");
    assert!(!find(Lang::Php, "a.php", PHP, Cmd::Defs("Mailer".into())).is_empty(), "class");
    assert!(!find(Lang::Php, "a.php", PHP, Cmd::Defs("deliver".into())).is_empty(), "method");
}

#[test]
fn php_writes_var_and_property() {
    assert!(lines(&find(Lang::Php, "a.php", PHP, Cmd::Writes("msg".into()))).contains(&3), "$msg =");
    let p = find(Lang::Php, "a.php", PHP, Cmd::Writes("$this->last".into()));
    assert!(lines(&p).contains(&4), "$this->last path: {:?}", lines(&p));
    // leaf 'last' also matches the property write
    assert!(lines(&find(Lang::Php, "a.php", PHP, Cmd::Writes("last".into()))).contains(&4));
}

#[test]
fn php_callers_method_and_dispatch() {
    let c = find(Lang::Php, "a.php", PHP, Cmd::Callers("greet".into()));
    assert!(c.iter().any(|h| h.extra.as_deref() == Some("in deliver()")), "callers: {:?}", c.iter().map(|h| h.extra.clone()).collect::<Vec<_>>());
    // dispatch: $cb = greet (value use), not the call or the definition
    let d = find(Lang::Php, "a.php", PHP, Cmd::Dispatch("greet".into()));
    assert!(lines(&d).contains(&11), "wiring: {:?}", lines(&d));
    assert!(!lines(&d).contains(&2), "not the def");
}
