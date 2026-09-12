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
usort($arr, "greet");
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
    // string-name callback: usort($arr, "greet") on line 13 is wiring too
    assert!(lines(&d).contains(&13), "string callback wiring: {:?}", lines(&d));
}

// ── Rust ───────────────────────────────────────────────────────────────────

const RUST: &str = r#"
struct Point { x: i32, y: i32 }
enum Dir { North, South }
trait Draw { fn draw(&self); }
impl Point {
    fn new() -> Point { Point { x: helper(), y: 0 } }
    fn shift(&mut self) { self.x = 1; other::log(); }
}
fn helper() -> i32 { 5 }
fn run() { let p = new(); p.shift(); register(helper); }
"#;

#[test]
fn rust_defs_struct_enum_trait_impl_fn() {
    for name in ["Point", "Dir", "Draw", "new", "shift", "helper", "run"] {
        assert!(!find(Lang::Rust, "a.rs", RUST, Cmd::Defs(name.into())).is_empty(), "def {}", name);
    }
}

#[test]
fn rust_writes_self_field() {
    let w = find(Lang::Rust, "a.rs", RUST, Cmd::Writes("self.x".into()));
    assert!(lines(&w).contains(&7), "self.x = 1: {:?}", lines(&w));
    assert!(lines(&find(Lang::Rust, "a.rs", RUST, Cmd::Writes("x".into()))).contains(&7), "leaf x");
}

#[test]
fn rust_callers_and_dispatch() {
    // helper() is called inside new(); `register(helper)` passes it as a value.
    let c = find(Lang::Rust, "a.rs", RUST, Cmd::Callers("helper".into()));
    assert!(c.iter().any(|h| h.extra.as_deref() == Some("in new()")), "callers: {:?}", c.iter().map(|h| h.extra.clone()).collect::<Vec<_>>());
    let d = find(Lang::Rust, "a.rs", RUST, Cmd::Dispatch("helper".into()));
    assert!(lines(&d).contains(&10), "value-use wiring: {:?}", lines(&d));
    assert!(!lines(&d).contains(&6), "not the call site");
    assert!(!lines(&d).contains(&9), "not the definition");
}

#[test]
fn rust_members_and_graph() {
    let m = find(Lang::Rust, "a.rs", RUST, Cmd::Members("Point".into()));
    assert!(lines(&m).contains(&2), "struct fields: {:?}", lines(&m));
    let g = build_graph(&[("a.rs".to_string(), RUST.to_string(), Lang::Rust)]);
    // run → new → helper (a scoped/method chain resolved by name).
    assert!(g.path("run", "helper").is_some(), "run → … → helper");
}

// ── C++ ────────────────────────────────────────────────────────────────────

const CPP: &str = r#"
namespace geo {
class Shape {
 public:
  double area_;
  virtual double scale(double f);
  void reset() { area_ = 0; }
};
double Shape::scale(double f) { area_ = f; return helper(f); }
double helper(double x) { return x * 2; }
}
int main() { geo::Shape s; s.scale(2.0); return 0; }
"#;

#[test]
fn cpp_defs_class_method_namespace() {
    for name in ["Shape", "scale", "helper", "main", "geo"] {
        assert!(!find(Lang::Cpp, "a.cpp", CPP, Cmd::Defs(name.into())).is_empty(), "def {}", name);
    }
}

#[test]
fn cpp_members_and_out_of_line_method() {
    let m = find(Lang::Cpp, "a.cpp", CPP, Cmd::Members("Shape".into()));
    assert!(lines(&m).contains(&5) && lines(&m).contains(&6), "class members: {:?}", lines(&m));
    // `double Shape::scale(...)` — out-of-line method resolved via qualified_identifier.
    let s = find(Lang::Cpp, "a.cpp", CPP, Cmd::Sig("scale".into()));
    assert!(s.iter().any(|h| h.text.contains("Shape::scale")), "sig: {:?}", s.iter().map(|h| h.text.clone()).collect::<Vec<_>>());
}

#[test]
fn cpp_writes_callers_and_no_false_dispatch() {
    let w = find(Lang::Cpp, "a.cpp", CPP, Cmd::Writes("area_".into()));
    assert!(lines(&w).contains(&7) && lines(&w).contains(&9), "area_ writes: {:?}", lines(&w));
    let c = find(Lang::Cpp, "a.cpp", CPP, Cmd::Callers("helper".into()));
    assert!(c.iter().any(|h| h.extra.as_deref() == Some("in scale()")), "callers: {:?}", c.iter().map(|h| h.extra.clone()).collect::<Vec<_>>());
    // The out-of-line definition name `Shape::scale` and the member call `s.scale()` must
    // NOT be counted as callback wiring.
    assert!(find(Lang::Cpp, "a.cpp", CPP, Cmd::Dispatch("scale".into())).is_empty(), "no false dispatch on a method");
}

#[test]
fn cpp_graph_main_to_helper() {
    let g = build_graph(&[("a.cpp".to_string(), CPP.to_string(), Lang::Cpp)]);
    // main → scale (s.scale) → helper.
    assert!(g.path("main", "helper").is_some(), "main → scale → helper");
}

// ── Python ─────────────────────────────────────────────────────────────────

const PY: &str = r#"
CONFIG = "/etc/x"

class Widget:
    """A widget."""
    label = "w"
    def render(self, depth):
        """Draw it."""
        total = 0
        total += depth
        return draw(total)

def build(count):
    w = Widget()
    return w.render(count)

def _helper():
    return build(1)
"#;

#[test]
fn py_defs_class_function_and_method() {
    assert!(!find(Lang::Py, "a.py", PY, Cmd::Defs("Widget".into())).is_empty(), "class");
    assert!(!find(Lang::Py, "a.py", PY, Cmd::Defs("build".into())).is_empty(), "function");
    assert!(!find(Lang::Py, "a.py", PY, Cmd::Defs("render".into())).is_empty(), "method");
}

#[test]
fn py_callers_resolve_through_attribute_calls() {
    let c = find(Lang::Py, "a.py", PY, Cmd::Callers("render".into()));
    assert!(c.iter().any(|h| h.extra.as_deref() == Some("in build()")), "w.render() attributed to build");
    let b = find(Lang::Py, "a.py", PY, Cmd::Callers("build".into()));
    assert!(b.iter().any(|h| h.extra.as_deref() == Some("in _helper()")));
}

#[test]
fn py_writes_plain_and_augmented() {
    let w = find(Lang::Py, "a.py", PY, Cmd::Writes("total".into()));
    assert_eq!(lines(&w).len(), 2, "assignment + augmented assignment: {:?}", lines(&w));
}

#[test]
fn py_members_are_the_class_body() {
    let m = find(Lang::Py, "a.py", PY, Cmd::Members("Widget".into()));
    assert!(!m.is_empty(), "class body members");
}

#[test]
fn py_docstring_is_the_doc_block() {
    let docs = pith::query::symbol_doc(&[("a.py".into(), PY.into(), Lang::Py)], "render");
    let d = docs.first().expect("render documented");
    assert_eq!(d.doc.as_deref(), Some("Draw it."), "PEP 257 docstring, not a comment above");
    assert!(d.params.contains(&"depth".to_string()), "params: {:?}", d.params);
}

// ── Go ─────────────────────────────────────────────────────────────────────

const GO: &str = r#"
package main

type Server struct {
	Addr string
	port int
}

// Serve starts the loop.
func (s *Server) Serve(n int) error {
	x := 0
	x = n
	return handle(x)
}

func handle(v int) error { return nil }

func main() {
	s := &Server{Addr: ":80"}
	_ = s.Serve(3)
}
"#;

#[test]
fn go_defs_func_method_and_type() {
    assert!(!find(Lang::Go, "a.go", GO, Cmd::Defs("handle".into())).is_empty(), "func");
    assert!(!find(Lang::Go, "a.go", GO, Cmd::Defs("Serve".into())).is_empty(), "method");
    assert!(!find(Lang::Go, "a.go", GO, Cmd::Defs("Server".into())).is_empty(), "type");
}

#[test]
fn go_callers_through_selector_and_plain_call() {
    let c = find(Lang::Go, "a.go", GO, Cmd::Callers("handle".into()));
    assert!(c.iter().any(|h| h.extra.as_deref() == Some("in Serve()")));
    let s = find(Lang::Go, "a.go", GO, Cmd::Callers("Serve".into()));
    assert!(s.iter().any(|h| h.extra.as_deref() == Some("in main()")), "s.Serve() → main");
}

#[test]
fn go_writes_short_declaration_and_assignment() {
    let w = find(Lang::Go, "a.go", GO, Cmd::Writes("x".into()));
    assert_eq!(lines(&w).len(), 2, "`x :=` and `x =`: {:?}", lines(&w));
}

#[test]
fn go_exported_is_decided_by_the_capital() {
    let g = build_graph(&[("a.go".into(), GO.into(), Lang::Go)]);
    let ex = g.exported_names();
    assert!(ex.contains(&"Serve"), "capitalised method is exported: {:?}", ex);
    assert!(!ex.contains(&"handle"), "lower-case func is package-private: {:?}", ex);
}

#[test]
fn go_members_are_struct_fields() {
    let m = find(Lang::Go, "a.go", GO, Cmd::Members("Server".into()));
    assert_eq!(m.len(), 2, "Addr + port: {:?}", lines(&m));
}

// ── Java ───────────────────────────────────────────────────────────────────

const JAVA: &str = r#"
package demo;

/** Greeter says hello. */
public class Greeter {
    private String name;
    public static final int MAX = 3;

    public Greeter(String n) { this.name = n; }

    /** Say hello. */
    public String greet(int times) {
        int i = 0;
        i = times;
        return render(i);
    }

    private String render(int n) { return name + n; }
}
"#;

#[test]
fn java_defs_class_method_constructor() {
    assert!(!find(Lang::Java, "a.java", JAVA, Cmd::Defs("Greeter".into())).is_empty(), "class");
    assert!(!find(Lang::Java, "a.java", JAVA, Cmd::Defs("greet".into())).is_empty(), "method");
}

#[test]
fn java_callers_through_method_invocation() {
    let c = find(Lang::Java, "a.java", JAVA, Cmd::Callers("render".into()));
    assert!(c.iter().any(|h| h.extra.as_deref() == Some("in greet()")), "{:?}", c.iter().map(|h| h.extra.clone()).collect::<Vec<_>>());
}

#[test]
fn java_members_and_visibility() {
    let m = find(Lang::Java, "a.java", JAVA, Cmd::Members("Greeter".into()));
    assert!(m.len() >= 4, "fields + ctor + methods: {:?}", lines(&m));
    let g = build_graph(&[("a.java".into(), JAVA.into(), Lang::Java)]);
    let ex = g.exported_names();
    assert!(ex.contains(&"greet"), "public method exported: {:?}", ex);
    assert!(!ex.contains(&"render"), "private method not exported: {:?}", ex);
}

#[test]
fn java_doc_block_survives_the_annotation_free_javadoc() {
    let docs = pith::query::symbol_doc(&[("a.java".into(), JAVA.into(), Lang::Java)], "greet");
    assert_eq!(docs.first().and_then(|d| d.doc.clone()).as_deref(), Some("Say hello."));
}

// ── Ruby ───────────────────────────────────────────────────────────────────

const RUBY: &str = r##"
module Greetings
  DEFAULT = "hi"

  class Greeter
    # Say hello.
    def greet(name)
      msg = DEFAULT
      render(msg, name)
    end

    def render(msg, name)
      "#{msg} #{name}"
    end
  end
end
"##;

#[test]
fn ruby_defs_method_class_module() {
    assert!(!find(Lang::Ruby, "a.rb", RUBY, Cmd::Defs("greet".into())).is_empty(), "method");
    assert!(!find(Lang::Ruby, "a.rb", RUBY, Cmd::Defs("Greeter".into())).is_empty(), "class");
    assert!(!find(Lang::Ruby, "a.rb", RUBY, Cmd::Defs("Greetings".into())).is_empty(), "module");
}

#[test]
fn ruby_callers_without_parentheses_still_resolve() {
    let c = find(Lang::Ruby, "a.rb", RUBY, Cmd::Callers("render".into()));
    assert!(c.iter().any(|h| h.extra.as_deref() == Some("in greet()")), "{:?}", c.iter().map(|h| h.extra.clone()).collect::<Vec<_>>());
}

#[test]
fn ruby_writes_local_assignment() {
    let w = find(Lang::Ruby, "a.rb", RUBY, Cmd::Writes("msg".into()));
    assert_eq!(lines(&w).len(), 1, "{:?}", lines(&w));
}

// ── C# ─────────────────────────────────────────────────────────────────────

const CS: &str = r#"
namespace Demo;

public class Counter
{
    public int Value { get; set; }
    private int step;

    /// <summary>Bump it.</summary>
    public int Bump(int by)
    {
        int x = 0;
        x = by;
        return Apply(x);
    }

    private int Apply(int n) { Value += n; return Value; }
}
"#;

#[test]
fn cs_defs_class_method_property() {
    assert!(!find(Lang::Cs, "a.cs", CS, Cmd::Defs("Counter".into())).is_empty(), "class");
    assert!(!find(Lang::Cs, "a.cs", CS, Cmd::Defs("Bump".into())).is_empty(), "method");
}

#[test]
fn cs_callers_and_writes() {
    let c = find(Lang::Cs, "a.cs", CS, Cmd::Callers("Apply".into()));
    assert!(c.iter().any(|h| h.extra.as_deref() == Some("in Bump()")));
    let w = find(Lang::Cs, "a.cs", CS, Cmd::Writes("x".into()));
    assert_eq!(lines(&w).len(), 2, "declarator + assignment: {:?}", lines(&w));
}

#[test]
fn cs_members_include_properties_and_fields() {
    let m = find(Lang::Cs, "a.cs", CS, Cmd::Members("Counter".into()));
    assert!(m.len() >= 4, "{:?}", lines(&m));
    let g = build_graph(&[("a.cs".into(), CS.into(), Lang::Cs)]);
    let ex = g.exported_names();
    assert!(ex.contains(&"Bump"), "public exported: {:?}", ex);
    assert!(!ex.contains(&"Apply"), "private not exported: {:?}", ex);
}

// ── Kotlin ─────────────────────────────────────────────────────────────────
// tree-sitter-kotlin names NO fields, so this pack addresses every child positionally or
// by kind. These tests pin that: a name resolved through `navigation_suffix`, a body
// found without a `body` field, and the inverted visibility rule (public by default).

const KT: &str = r#"
package demo

class Counter(private val step: Int) {
    companion object { const val ZERO = 0 }
    var value: Int = 0

    /** Bump it. */
    fun bump(by: Int): Int {
        var x = 0
        x = by
        value += x
        return apply(x)
    }

    private fun apply(n: Int): Int = n + step
}

interface Talker { fun talk(): String }

object Registry { val all = mutableMapOf<String, Counter>() }

enum class Color(val hex: Int) { RED(0xff0000) }

typealias Handler = (String) -> Unit

fun topLevel(c: Counter): Int = c.bump(1)
"#;

#[test]
fn kt_defs_cover_class_object_interface_enum_and_typealias() {
    for name in ["Counter", "bump", "Talker", "Registry", "Color", "Handler", "topLevel"] {
        assert!(!find(Lang::Kt, "a.kt", KT, Cmd::Defs(name.into())).is_empty(), "no def for {}", name);
    }
}

#[test]
fn kt_callers_resolve_through_the_navigation_suffix() {
    // `c.bump(1)` — the name lives one level down, in a navigation_suffix, and the
    // enclosing function has no `name` field to read it from either.
    let c = find(Lang::Kt, "a.kt", KT, Cmd::Callers("bump".into()));
    assert!(c.iter().any(|h| h.extra.as_deref() == Some("in topLevel()")), "{:?}", lines(&c));
    let a = find(Lang::Kt, "a.kt", KT, Cmd::Callers("apply".into()));
    assert!(a.iter().any(|h| h.extra.as_deref() == Some("in bump()")), "{:?}", lines(&a));
}

#[test]
fn kt_writes_separate_the_local_from_the_property() {
    let w = find(Lang::Kt, "a.kt", KT, Cmd::Writes("x".into()));
    assert_eq!(lines(&w).len(), 2, "declaration + assignment: {:?}", lines(&w));
    assert!(!find(Lang::Kt, "a.kt", KT, Cmd::Writes("value".into())).is_empty(), "`value += x`");
}

#[test]
fn kt_members_and_the_inverted_visibility_rule() {
    let m = find(Lang::Kt, "a.kt", KT, Cmd::Members("Counter".into()));
    assert!(m.len() >= 3, "{:?}", lines(&m));
    // Kotlin is public BY DEFAULT: the surface is what `private` does not remove.
    let g = build_graph(&[("a.kt".into(), KT.into(), Lang::Kt)]);
    let ex = g.exported_names();
    assert!(ex.contains(&"bump"), "default visibility is public: {:?}", ex);
    assert!(!ex.contains(&"apply"), "private is off the surface: {:?}", ex);
}

/// A Python body starts at the first STATEMENT, four columns in — so a plan that writes
/// its block indented (the only way it reads correctly) used to land it indented twice,
/// and a two-statement body came out with the first line deeper than the rest.
#[test]
fn a_python_body_is_replaced_at_its_own_indentation() {
    use std::fs;
    use std::process::Command;
    let d = std::env::temp_dir().join("pith_py_indent");
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("a.py"), "def helper(n):\n    a = n * 2\n    return a\n\ndef other():\n    pass\n").unwrap();
    fs::write(d.join("plan.txt"), "body helper\n<<<\n    total = n * 3\n    return total\n>>>\n").unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_pith"))
        .current_dir(&d)
        .args(["edit", "--plan", "plan.txt"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let got = fs::read_to_string(d.join("a.py")).unwrap();
    assert_eq!(
        got, "def helper(n):\n    total = n * 3\n    return total\n\ndef other():\n    pass\n",
        "every line of the new body sits at the same column"
    );
}

/// `export` applies to the declaration it sits on, not to everything nested inside it.
/// Walking the whole ancestor chain made every arrow function inside an exported React
/// component read as part of the public API.
#[test]
fn only_the_exported_declaration_is_exported_in_typescript() {
    use pith::lang::Lang;
    use pith::query::file_defs;
    let src = "export default function App() {\n\
               const track = (p: number) => p + 1;\n\
               return track(1);\n\
               }\n\
               export const shown = (n: number) => n;\n\
               const hidden = (n: number) => n;\n";
    let defs = file_defs(src, Lang::Tsx);
    let find = |n: &str| defs.iter().find(|d| d.name == n).unwrap_or_else(|| panic!("{} not found in {:?}", n, defs.iter().map(|d| &d.name).collect::<Vec<_>>()));
    assert!(find("App").exported, "the exported function is exported");
    assert!(find("shown").exported, "so is an exported const");
    assert!(!find("track").exported, "a function nested inside it is NOT");
    assert!(!find("hidden").exported, "and neither is a plain const");

    // A method of an exported class IS public API, so the walk passes through a class
    // body — it is a function body it must stop at, not any nesting at all.
    let cls = "export class Repo {\n  find(): number { return 1; }\n}\n";
    let defs = file_defs(cls, Lang::Ts);
    assert!(defs.iter().find(|d| d.name == "find").expect("find").exported, "{:?}", defs.iter().map(|d| &d.name).collect::<Vec<_>>());
}
