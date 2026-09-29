//! Homonym resolution hints: what a CALL SITE says about which definition it means.
//!
//! The graph keys every definition by site, and a bare name defined more than once used
//! to resolve by path proximity alone. That is right for `self.run()` and wrong for
//! `pith::cli::run()` called from `zest/src/main.rs`, which sits no closer to pith's `run`
//! than to magnus's. The call site usually says which one it means — the path it is
//! qualified with (`pith::cli::`), the type it is called on (`Graph::new`), or the
//! import that brought the name into the file (`use crate::cache::save`). This module
//! turns those into plain tokens, and a definition whose path or enclosing type carries
//! the tokens is the one meant. No types, no inference: token overlap, deterministic.

use crate::lang::Lang;
use std::collections::HashMap;
use tree_sitter::Node;

/// Tokens compare case- and separator-blind: `FooBar`, `foo_bar` and `foo-bar` are one
/// token, because a type `FooBar` lives in `foo_bar.rs` and a module `foo-bar` is
/// imported as `foo_bar`.
pub fn norm(s: &str) -> String {
    s.chars().filter(|c| *c != '_' && *c != '-').flat_map(|c| c.to_lowercase()).collect()
}

/// Words that qualify a call without saying WHERE its definition lives.
const NOISE: &[&str] = &[
    "self", "Self", "this", "super", "crate", "cls", "parent", "static", "new", "base", "it",
    "std", "core", "alloc",
];

/// The identifiers of a qualifier (`pith::cli::`, `self.graph.`, `Foo::<T>::`), with
/// argument lists, generics and index expressions dropped — `make(x).run()` is qualified
/// by `make`, not by `x`.
fn qual_tokens(prefix: &str) -> Vec<String> {
    let mut flat = String::new();
    let mut depth = 0i32;
    for c in prefix.chars() {
        match c {
            '(' | '[' | '<' | '{' => depth += 1,
            ')' | ']' | '>' | '}' if depth > 0 => depth -= 1,
            // `->` is a C/PHP member access, not a closing generic.
            '>' => flat.push(' '),
            _ if depth == 0 => flat.push(c),
            _ => {}
        }
    }
    flat.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|t| !t.is_empty() && !NOISE.contains(t) && !t.chars().next().unwrap().is_ascii_digit())
        .map(|t| t.to_string())
        .collect()
}

/// What a file's imports say: `name → where it came from`, and file-wide "weak" hints
/// (`#include "graph.h"`, `use a::b::*`) that apply to any call no stronger hint covers.
#[derive(Default, Debug)]
pub struct Imports {
    pub named: HashMap<String, Vec<String>>,
    pub weak: Vec<String>,
}

/// Collect the imports of a file. Walks the tree but not into function bodies — an
/// import inside a function is rare, and a body is where most of a file's nodes are.
pub fn imports(root: Node, src: &[u8], lang: Lang) -> Imports {
    let mut out = Imports::default();
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        let t = || n.utf8_text(src).unwrap_or("");
        match (lang, n.kind()) {
            (Lang::Rust, "use_declaration") => {
                let s = t();
                let s = s.trim().trim_end_matches(';');
                let s = s.find("use ").map(|i| &s[i + 4..]).unwrap_or(s);
                expand_path(&[], s, "::", &mut out);
                continue;
            }
            (Lang::Php, "namespace_use_declaration") => {
                let s = t().trim().trim_end_matches(';');
                let s = s.strip_prefix("use").unwrap_or(s).trim();
                let s = s.strip_prefix("function ").or_else(|| s.strip_prefix("const ")).unwrap_or(s);
                expand_path(&[], s.trim_start_matches('\\'), "\\", &mut out);
                continue;
            }
            (Lang::Java, "import_declaration") | (Lang::Kt, "import_header") | (Lang::Kt, "import") => {
                let s = t().trim().trim_end_matches(';');
                let s = s.strip_prefix("import").unwrap_or(s).trim();
                let s = s.strip_prefix("static ").unwrap_or(s);
                expand_path(&[], s, ".", &mut out);
                continue;
            }
            (Lang::Cs, "using_directive") => {
                let s = t().trim().trim_end_matches(';');
                let s = s.strip_prefix("global ").unwrap_or(s);
                let s = s.strip_prefix("using").unwrap_or(s).trim();
                let s = s.strip_prefix("static ").unwrap_or(s);
                match s.split_once('=') {
                    Some((alias, path)) => {
                        let toks: Vec<String> = path.trim().split('.').map(str::to_string).collect();
                        out.named.insert(alias.trim().to_string(), toks);
                    }
                    None => out.weak.extend(s.split('.').map(str::to_string)),
                }
                continue;
            }
            (Lang::Py, "import_from_statement") => {
                let s = t().replace(['(', ')', '\n', '\\'], " ");
                if let Some((m, names)) = s.trim().strip_prefix("from").and_then(|r| r.split_once(" import ")) {
                    let module: Vec<String> = m.trim().split('.').filter(|x| !x.is_empty()).map(str::to_string).collect();
                    for item in names.split(',') {
                        let item = item.trim();
                        if item == "*" {
                            out.weak.extend(module.iter().cloned());
                            continue;
                        }
                        let (name, alias) = item.split_once(" as ").map(|(a, b)| (a.trim(), b.trim())).unwrap_or((item, item));
                        if !name.is_empty() {
                            // The name may itself be a module (`from pkg import cache`), so it
                            // is part of where a call through it comes from.
                            let mut toks = module.clone();
                            toks.push(name.to_string());
                            out.named.insert(alias.to_string(), toks);
                        }
                    }
                }
                continue;
            }
            (Lang::Py, "import_statement") => {
                let s = t().trim().strip_prefix("import").unwrap_or("").to_string();
                for item in s.split(',') {
                    if let Some((path, alias)) = item.split_once(" as ") {
                        out.named.insert(alias.trim().to_string(), path.trim().split('.').map(str::to_string).collect());
                    }
                }
                continue;
            }
            (Lang::Js | Lang::Ts | Lang::Tsx, "import_statement") => {
                js_import(t(), &mut out);
                continue;
            }
            (Lang::Go, "import_spec") => {
                let s = t().trim();
                let (alias, path) = match s.find('"') {
                    Some(i) => (s[..i].trim(), s[i..].trim_matches(['"', '`'])),
                    None => continue,
                };
                let toks: Vec<String> = path.split('/').map(str::to_string).collect();
                let name = if alias.is_empty() || alias == "_" || alias == "." { toks.last().cloned().unwrap_or_default() } else { alias.to_string() };
                if alias == "." {
                    out.weak.extend(toks);
                } else {
                    out.named.insert(name, toks);
                }
                continue;
            }
            (Lang::C | Lang::Cpp, "preproc_include") => {
                if let Some(p) = n.child_by_field_name("path") {
                    let p = p.utf8_text(src).unwrap_or("").trim_matches(['"', '<', '>']);
                    out.weak.extend(path_tokens(p));
                }
                continue;
            }
            _ => {}
        }
        if n != root && lang.is_def_kind(n.kind()) {
            continue;
        }
        for i in (0..n.named_child_count()).rev() {
            if let Some(c) = n.named_child(i) {
                stack.push(c);
            }
        }
    }
    out
}

/// `import X, { a as b, c } from "./dir/mod"` / `import * as ns from "pkg"`.
fn js_import(s: &str, out: &mut Imports) {
    let q = match s.rfind(['"', '\'']) {
        Some(end) => match s[..end].rfind(['"', '\'']) {
            Some(start) => &s[start + 1..end],
            None => return,
        },
        None => return,
    };
    let toks = path_tokens(q);
    let clause = match s.find(" from ") {
        Some(i) => s[..i].trim().strip_prefix("import").unwrap_or("").trim(),
        None => return, // `import "./side-effect"` names nothing.
    };
    let clause = clause.strip_prefix("type ").unwrap_or(clause);
    let (outside, inside) = match (clause.find('{'), clause.rfind('}')) {
        (Some(a), Some(b)) if a < b => (format!("{} {}", &clause[..a], &clause[b + 1..]), &clause[a + 1..b]),
        _ => (clause.to_string(), ""),
    };
    for item in outside.split(',').chain(inside.split(',')) {
        let item = item.trim().trim_start_matches("type ").trim();
        if item.is_empty() {
            continue;
        }
        let name = match item.split_once(" as ") {
            Some((_, alias)) => alias.trim(),
            None => item,
        };
        let name = name.trim_start_matches("* ").trim();
        if !name.is_empty() && name != "*" {
            out.named.insert(name.to_string(), toks.clone());
        }
    }
}

/// A module path as tokens: `../graph/build.ts` → `graph`, `build`.
fn path_tokens(p: &str) -> Vec<String> {
    p.split(['/', '\\'])
        .filter(|s| !s.is_empty() && *s != "." && *s != ".." && !s.starts_with('@'))
        .map(|s| s.split('.').next().unwrap_or(s).to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Expand one `use` tree — `a::b::{c, d::e as f, self, *}` — into its imported names.
fn expand_path(prefix: &[String], s: &str, sep: &str, out: &mut Imports) {
    let s = s.trim();
    if s.is_empty() {
        return;
    }
    if let (Some(open), true) = (s.find('{'), s.ends_with('}')) {
        let mut base = prefix.to_vec();
        base.extend(s[..open].split(sep).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string));
        let inner = &s[open + 1..s.len() - 1];
        let mut depth = 0;
        let mut start = 0;
        for (i, c) in inner.char_indices() {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                ',' if depth == 0 => {
                    expand_path(&base, &inner[start..i], sep, out);
                    start = i + 1;
                }
                _ => {}
            }
        }
        expand_path(&base, &inner[start..], sep, out);
        return;
    }
    let (path, alias) = match s.split_once(" as ") {
        Some((p, a)) => (p.trim(), Some(a.trim())),
        None => (s, None),
    };
    let mut segs: Vec<String> = prefix.to_vec();
    segs.extend(path.split(sep).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string));
    let last = match segs.pop() {
        Some(l) => l,
        None => return,
    };
    if last == "*" {
        out.weak.extend(segs);
        return;
    }
    if last == "self" {
        if let Some(m) = segs.last().cloned() {
            out.named.insert(alias.unwrap_or(&m).to_string(), segs);
        }
        return;
    }
    // The imported name is a module as often as it is a function (`use crate::cache;`
    // then `cache::save()`), so the name itself is part of its own origin.
    let mut toks = segs;
    toks.push(last.clone());
    out.named.insert(alias.unwrap_or(&last).to_string(), toks);
}

/// The hint tokens for one call: what its qualifier says, each qualifier word widened by
/// the import that defines it, or — for an unqualified call — the import of the name
/// itself. Normalised and deduplicated.
pub fn call_hints(prefix: &str, callee: &str, imports: &Imports) -> Vec<String> {
    let q = qual_tokens(prefix);
    let mut out: Vec<String> = Vec::new();
    let push = |t: &str, out: &mut Vec<String>| {
        let t = norm(t);
        if !t.is_empty() && !NOISE.iter().any(|n| norm(n) == t) && !out.contains(&t) {
            out.push(t);
        }
    };
    if q.is_empty() {
        if let Some(toks) = imports.named.get(callee) {
            for t in toks.iter().filter(|t| t.as_str() != callee) {
                push(t, &mut out);
            }
        }
    }
    for t in &q {
        push(t, &mut out);
        if let Some(toks) = imports.named.get(t) {
            for u in toks {
                push(u, &mut out);
            }
        }
    }
    out
}

/// The type or module a definition belongs to — `impl Graph`, `class Parser`, the Go
/// receiver `(g *Graph)`, the `Foo::` of a C++ out-of-line method — or "" at top level.
pub fn container(fn_node: Node, decl: Node, src: &[u8], lang: Lang) -> String {
    let text = |n: Node| n.utf8_text(src).unwrap_or("").to_string();
    if lang == Lang::Cpp {
        let d = text(decl);
        if let Some(i) = d.rfind("::") {
            if let Some(t) = qual_tokens(&d[..i]).pop() {
                return t;
            }
        }
    }
    if lang == Lang::Go && fn_node.kind() == "method_declaration" {
        if let Some(r) = fn_node.child_by_field_name("receiver") {
            if let Some(t) = qual_tokens(&text(r).replace('*', " ")).pop() {
                return t;
            }
        }
    }
    let mut cur = fn_node.parent();
    while let Some(p) = cur {
        let k = p.kind();
        if k == "impl_item" {
            if let Some(t) = p.child_by_field_name("type") {
                // `impl<T> Trait for Foo<T>` → Foo; the generics are not a location.
                return qual_tokens(&text(t)).pop().unwrap_or_default();
            }
        }
        let is_type = k.contains("class")
            || k.contains("interface")
            || k.contains("trait")
            || k.contains("struct")
            || k.contains("enum")
            || k.contains("record")
            || k == "object_declaration"
            || k == "companion_object"
            || k == "module";
        if is_type && !k.ends_with("body") && !k.ends_with("_list") {
            let name = p.child_by_field_name("name").or_else(|| {
                (0..p.named_child_count()).filter_map(|i| p.named_child(i)).find(|c| matches!(c.kind(), "type_identifier" | "identifier" | "constant" | "simple_identifier"))
            });
            if let Some(nm) = name {
                return text(nm);
            }
        }
        cur = p.parent();
    }
    String::new()
}

/// How many of `hints` a definition at `path` inside `container` carries: its directory
/// names, its file stem and its type all count.
pub fn score(hints: &[String], path: &str, container: &str) -> usize {
    if hints.is_empty() {
        return 0;
    }
    let mut here: Vec<String> = path.split('/').map(|c| norm(c.split('.').next().unwrap_or(c))).collect();
    if !container.is_empty() {
        here.push(norm(container));
    }
    hints.iter().filter(|h| here.contains(h)).count()
}

/// Languages that call each other by name without any FFI ceremony share a family, so a
/// C++ caller can still land on a C definition; any other cross-language match loses to
/// a same-family one.
pub fn family(path: &str) -> u8 {
    match Lang::from_path(std::path::Path::new(path)) {
        Some(Lang::C | Lang::Cpp) => 1,
        Some(Lang::Js | Lang::Ts | Lang::Tsx) => 2,
        Some(l) => 10 + l as u8,
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn imports_of(lang: Lang, src: &str) -> Imports {
        let tree = crate::query::parse_with(lang, src).expect("parses");
        imports(tree.root_node(), src.as_bytes(), lang)
    }

    #[test]
    fn qualifiers_keep_the_path_and_drop_the_noise() {
        assert_eq!(qual_tokens("pith::cli::"), vec!["pith", "cli"]);
        assert_eq!(qual_tokens("self.graph."), vec!["graph"]);
        assert_eq!(qual_tokens("Vec::<u8>::"), vec!["Vec"]);
        assert_eq!(qual_tokens("make(x, y).run_it(z)."), vec!["make", "run_it"]);
        assert_eq!(qual_tokens("$this->cache->"), vec!["cache"]);
        assert_eq!(qual_tokens("new "), Vec::<String>::new());
    }

    #[test]
    fn rust_use_trees_expand() {
        let im = imports_of(Lang::Rust, "use crate::{cache, query::build_graph as bg};\nuse pith::walk::*;\nuse a::b::{self};\nfn f() {}\n");
        assert_eq!(im.named.get("cache"), Some(&vec!["crate".to_string(), "cache".to_string()]));
        assert_eq!(im.named.get("bg").map(|v| v.join("::")), Some("crate::query::build_graph".to_string()));
        assert_eq!(im.named.get("b").map(|v| v.join("::")), Some("a::b".to_string()));
        assert_eq!(im.weak, vec!["pith", "walk"]);
    }

    #[test]
    fn python_js_go_java_php_c_imports() {
        let py = imports_of(Lang::Py, "from pkg.store import save as persist, load\nimport numpy.linalg as la\n");
        assert_eq!(py.named.get("persist").map(|v| v.join(".")), Some("pkg.store.save".to_string()));
        assert_eq!(py.named.get("la").map(|v| v.join(".")), Some("numpy.linalg".to_string()));

        let js = imports_of(Lang::Ts, "import Def, { run as go, stop } from '../engine/core';\nimport * as ns from './util/ns.js';\n");
        assert_eq!(js.named.get("go"), Some(&vec!["engine".to_string(), "core".to_string()]));
        assert!(js.named.contains_key("Def") && js.named.contains_key("stop"));
        assert_eq!(js.named.get("ns"), Some(&vec!["util".to_string(), "ns".to_string()]));

        let go = imports_of(Lang::Go, "package m\nimport (\n  \"example.com/app/store\"\n  st \"example.com/app/state\"\n)\n");
        assert_eq!(go.named.get("store").and_then(|v| v.last()).map(|s| s.as_str()), Some("store"));
        assert_eq!(go.named.get("st").and_then(|v| v.last()).map(|s| s.as_str()), Some("state"));

        let java = imports_of(Lang::Java, "import com.acme.io.Reader;\nimport static com.acme.Util.helper;\nclass A {}\n");
        assert_eq!(java.named.get("Reader").map(|v| v.join(".")), Some("com.acme.io.Reader".to_string()));
        assert!(java.named.contains_key("helper"));

        let php = imports_of(Lang::Php, "<?php\nuse App\\Store\\{Cache, Disk as D};\n");
        assert_eq!(php.named.get("D").map(|v| v.join("/")), Some("App/Store/Disk".to_string()));

        let c = imports_of(Lang::C, "#include \"graph/build.h\"\n#include <stdio.h>\nint main(void){return 0;}\n");
        assert!(c.weak.contains(&"build".to_string()) && c.weak.contains(&"graph".to_string()));
    }

    #[test]
    fn hints_widen_through_imports() {
        let im = imports_of(Lang::Rust, "use crate::cache;\nuse crate::query::build_graph;\n");
        assert_eq!(call_hints("cache::", "save", &im), vec!["cache"]);
        assert_eq!(call_hints("", "build_graph", &im), vec!["query"]);
        assert_eq!(call_hints("self.", "run", &im), Vec::<String>::new());
        assert_eq!(score(&["pith".into(), "cli".into()], "pith/src/cli.rs", ""), 2);
        assert_eq!(score(&["graph".into()], "pith/src/query.rs", "Graph"), 1);
    }
}
