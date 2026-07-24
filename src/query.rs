//! The AST search engine. One tree-sitter-c parse per file; structural matching for
//! every command. No text predicates — captures are compared in Rust, which keeps
//! the queries trivial and the matching exact (no regex false positives).
//!
//! Performance: the query for a command is compiled ONCE (`prepare`) and shared
//! across worker threads, and each thread reuses a single `Parser` (thread-local)
//! instead of recreating one per file. `grep` skips parsing entirely.

use crate::model::{Hit, Kind, Opts};
use std::cell::RefCell;
use tree_sitter::{Node, Parser, Query, QueryCursor};

/// What the user asked pith to find.
#[derive(Clone)]
pub enum Cmd {
    Defs(String),
    Sig(String),
    Refs(String),
    Callers(String),
    Calls(String),
    Writes(String),
    Members(String),
    Grep(String),
}

thread_local! {
    /// One parser per worker thread, language set once. Reused across every file the
    /// thread handles — avoids a Parser::new + set_language on each of hundreds of files.
    static PARSER: RefCell<Parser> = RefCell::new({
        let mut p = Parser::new();
        p.set_language(&tree_sitter_c::language())
            .expect("load tree-sitter-c grammar");
        p
    });
}

// ── query sources (compiled once via `prepare`) ─────────────────────────────

const DEFS_Q: &str = r#"
    (function_definition declarator: (_) @decl) @fn
    (declaration declarator: (function_declarator declarator: (_) @decl)) @proto
    (struct_specifier name: (type_identifier) @decl) @agg
    (union_specifier name: (type_identifier) @decl) @agg
    (enum_specifier name: (type_identifier) @decl) @agg
    (type_definition declarator: (_) @decl) @td
    (preproc_def name: (identifier) @decl) @macro
    (preproc_function_def name: (identifier) @decl) @macro
"#;
const REFS_Q: &str = r#"
    (identifier) @id
    (field_identifier) @id
    (type_identifier) @id
"#;
const CALLS_Q: &str = r#"(call_expression function: (_) @fn arguments: (argument_list) @args) @call"#;
const WRITES_Q: &str = r#"
    (assignment_expression left: (_) @lhs) @w
    (init_declarator declarator: (_) @lhs) @w
    (update_expression argument: (_) @lhs) @w
"#;
const MEMBERS_Q: &str = r#"
    (struct_specifier name: (type_identifier) @n body: (field_declaration_list) @body)
    (union_specifier  name: (type_identifier) @n body: (field_declaration_list) @body)
"#;

fn query_src(cmd: &Cmd) -> Option<&'static str> {
    Some(match cmd {
        Cmd::Defs(_) | Cmd::Sig(_) => DEFS_Q,
        Cmd::Refs(_) => REFS_Q,
        Cmd::Callers(_) | Cmd::Calls(_) => CALLS_Q,
        Cmd::Writes(_) => WRITES_Q,
        Cmd::Members(_) => MEMBERS_Q,
        Cmd::Grep(_) => return None,
    })
}

/// A command with its query compiled once. Sync — safe to share by reference across
/// the rayon worker pool.
pub struct Prepared {
    pub cmd: Cmd,
    query: Option<Query>,
}

/// Compile the command's query a single time up front.
pub fn prepare(cmd: Cmd) -> Prepared {
    let lang = tree_sitter_c::language();
    let query = query_src(&cmd).and_then(|s| Query::new(&lang, s).ok());
    Prepared { cmd, query }
}

/// Search one already-read file with a prepared command. `path` labels the hits.
pub fn search_file(path: &str, src: &str, prep: &Prepared, opts: &Opts) -> Vec<Hit> {
    let mut hits = Vec::new();

    // grep needs no AST — read lines directly, skip the parse cost entirely.
    if let Cmd::Grep(pat) = &prep.cmd {
        grep(src.as_bytes(), path, pat, &mut hits);
        return hits;
    }

    let tree = match PARSER.with(|p| p.borrow_mut().parse(src, None)) {
        Some(t) => t,
        None => return hits,
    };
    let root = tree.root_node();
    let bytes = src.as_bytes();
    let q = match &prep.query {
        Some(q) => q,
        None => return hits,
    };

    match &prep.cmd {
        Cmd::Defs(name) => defs(q, root, bytes, path, name, &mut hits, false),
        Cmd::Sig(name) => defs(q, root, bytes, path, name, &mut hits, true),
        Cmd::Refs(name) => refs(q, root, bytes, path, name, &mut hits),
        Cmd::Callers(name) => calls(q, root, bytes, path, name, opts, true, &mut hits),
        Cmd::Calls(name) => calls(q, root, bytes, path, name, opts, false, &mut hits),
        Cmd::Writes(name) => writes(q, root, bytes, path, name, &mut hits),
        Cmd::Members(name) => members(q, root, bytes, path, name, &mut hits),
        Cmd::Grep(_) => unreachable!(),
    }
    hits
}

// ── helpers ────────────────────────────────────────────────────────────────

fn text<'a>(n: Node, src: &'a [u8]) -> &'a str {
    n.utf8_text(src).unwrap_or("")
}

fn line_of(n: Node, src: &[u8]) -> (usize, usize, String) {
    let sp = n.start_position();
    let line = src_line(src, sp.row);
    (sp.row + 1, sp.column + 1, line)
}

/// The verbatim source line at 0-based `row`, trimmed of trailing whitespace and
/// capped so a minified line can't blow the budget. Never fabricated.
fn src_line(src: &[u8], row: usize) -> String {
    let s = std::str::from_utf8(src).unwrap_or("");
    let raw = s.lines().nth(row).unwrap_or("");
    let t = raw.trim();
    if t.len() > 240 {
        format!("{}…", &t[..t.char_indices().nth(240).map(|(i, _)| i).unwrap_or(t.len())])
    } else {
        t.to_string()
    }
}

fn run_q<'a>(query: &'a Query, root: Node<'a>, src: &'a [u8], mut f: impl FnMut(&tree_sitter::QueryMatch, &Query)) {
    let mut cur = QueryCursor::new();
    for m in cur.matches(query, root, src) {
        f(&m, query);
    }
}

fn cap<'a>(m: &tree_sitter::QueryMatch<'a, 'a>, q: &Query, name: &str) -> Option<Node<'a>> {
    let idx = q.capture_index_for_name(name)?;
    m.captures.iter().find(|c| c.index == idx).map(|c| c.node)
}

/// The identifier reached by unwrapping pointer/array/paren declarators — i.e. the
/// symbol actually being named or written. `a[i]` → `a`, `*p` → `p`, `(x)` → `x`.
fn base_ident<'a>(mut n: Node<'a>, src: &'a [u8]) -> Option<(Node<'a>, String)> {
    loop {
        match n.kind() {
            "identifier" | "field_identifier" | "type_identifier" => {
                return Some((n, text(n, src).to_string()));
            }
            "field_expression" => {
                // written symbol is the field being assigned: a->b.c  ⇒  c
                let f = n.child_by_field_name("field")?;
                return Some((f, text(f, src).to_string()));
            }
            "function_declarator" | "pointer_declarator" | "array_declarator"
            | "parenthesized_declarator" | "pointer_expression" | "subscript_expression"
            | "parenthesized_expression" | "init_declarator" => {
                n = n
                    .child_by_field_name("declarator")
                    .or_else(|| n.child_by_field_name("argument"))
                    .or_else(|| n.child_by_field_name("value"))
                    .or_else(|| n.named_child(0))?;
            }
            _ => return None,
        }
    }
}

/// Name of the function_definition enclosing `n`, if any (for `callers`).
fn enclosing_fn(n: Node, src: &[u8]) -> Option<String> {
    let mut cur = n.parent();
    while let Some(p) = cur {
        if p.kind() == "function_definition" {
            let d = p.child_by_field_name("declarator")?;
            let (_, name) = base_ident(d, src)?;
            return Some(name);
        }
        cur = p.parent();
    }
    None
}

// ── commands ───────────────────────────────────────────────────────────────

fn defs(q: &Query, root: Node, src: &[u8], path: &str, name: &str, hits: &mut Vec<Hit>, sig: bool) {
    let kind = if sig { Kind::Sig } else { Kind::Def };
    run_q(q, root, src, |m, query| {
        let decl = match cap(m, query, "decl") {
            Some(n) => n,
            None => return,
        };
        let (_, got) = match base_ident(decl, src) {
            Some(v) => v,
            None => return,
        };
        if got != name {
            return;
        }
        let hit_cap = m
            .captures
            .iter()
            .find(|c| query.capture_names()[c.index as usize] != "decl");
        let hit_node = hit_cap.map(|c| c.node).unwrap_or(decl);
        // A forward declaration / prototype ranks after the real definition.
        let is_proto = hit_cap
            .map(|c| query.capture_names()[c.index as usize] == "proto")
            .unwrap_or(false);
        let rank = if is_proto { 1 } else { 0 };
        if sig {
            emit_sig(path, hit_node, src, rank, hits);
        } else {
            let (line, col, t) = line_of(hit_node, src);
            hits.push(Hit { path: path.into(), line, col, kind, text: t, extra: None, rank });
        }
    });
}

/// Emit a signature: leading doc-comment (if adjacent) + the declaration up to the
/// body's opening brace. Never the body — that's the whole point of `sig`.
fn emit_sig(path: &str, node: Node, src: &[u8], rank: u8, hits: &mut Vec<Hit>) {
    let start = node.start_byte();
    let end = node
        .child_by_field_name("body")
        .map(|b| b.start_byte())
        .unwrap_or_else(|| node.end_byte());
    let raw = std::str::from_utf8(&src[start..end.max(start)]).unwrap_or("");
    let mut sig_txt: String = raw.trim().replace('\n', " ").split_whitespace().collect::<Vec<_>>().join(" ");
    if sig_txt.len() > 240 {
        sig_txt.truncate(240);
        sig_txt.push('…');
    }
    let mut doc = None;
    if let Some(prev) = node.prev_sibling() {
        if prev.kind() == "comment" && node.start_position().row.saturating_sub(prev.end_position().row) <= 1 {
            let c = text(prev, src).trim().replace('\n', " ");
            doc = Some(if c.len() > 200 { format!("{}…", &c[..200]) } else { c });
        }
    }
    let sp = node.start_position();
    hits.push(Hit {
        path: path.into(),
        line: sp.row + 1,
        col: sp.column + 1,
        kind: Kind::Sig,
        text: sig_txt,
        extra: doc,
        rank,
    });
}

fn refs(q: &Query, root: Node, src: &[u8], path: &str, name: &str, hits: &mut Vec<Hit>) {
    run_q(q, root, src, |m, query| {
        if let Some(n) = cap(m, query, "id") {
            if text(n, src) == name {
                let (line, col, t) = line_of(n, src);
                hits.push(Hit::new(path, line, col, Kind::Ref, t));
            }
        }
    });
}

fn calls(q: &Query, root: Node, src: &[u8], path: &str, name: &str, opts: &Opts, caller_mode: bool, hits: &mut Vec<Hit>) {
    run_q(q, root, src, |m, query| {
        let fnode = match cap(m, query, "fn") {
            Some(n) => n,
            None => return,
        };
        let target = match fnode.kind() {
            "identifier" => text(fnode, src).to_string(),
            "field_expression" => fnode
                .child_by_field_name("field")
                .map(|f| text(f, src).to_string())
                .unwrap_or_default(),
            _ => return,
        };
        if target != name {
            return;
        }
        if let Some(sub) = &opts.arg {
            let args = cap(m, query, "args").map(|a| text(a, src)).unwrap_or("");
            if !args.contains(sub.as_str()) {
                return;
            }
        }
        let call = cap(m, query, "call").unwrap_or(fnode);
        let (line, col, t) = line_of(call, src);
        let extra = if caller_mode { enclosing_fn(call, src).map(|f| format!("in {}()", f)) } else { None };
        let kind = if caller_mode { Kind::Caller } else { Kind::Call };
        hits.push(Hit { extra, ..Hit::new(path, line, col, kind, t) });
    });
}

fn writes(q: &Query, root: Node, src: &[u8], path: &str, name: &str, hits: &mut Vec<Hit>) {
    run_q(q, root, src, |m, query| {
        let lhs = match cap(m, query, "lhs") {
            Some(n) => n,
            None => return,
        };
        let got = match base_ident(lhs, src) {
            Some((_, s)) => s,
            None => return,
        };
        if got != name {
            return;
        }
        let w = cap(m, query, "w").unwrap_or(lhs);
        let (line, col, t) = line_of(w, src);
        hits.push(Hit::new(path, line, col, Kind::Write, t));
    });
}

/// Fields of a struct/union — one line each, so an agent can learn a type's shape
/// without reading (and paying for) the whole definition.
fn members(q: &Query, root: Node, src: &[u8], path: &str, name: &str, hits: &mut Vec<Hit>) {
    run_q(q, root, src, |m, query| {
        let nn = match cap(m, query, "n") {
            Some(n) => n,
            None => return,
        };
        if text(nn, src) != name {
            return;
        }
        let body = match cap(m, query, "body") {
            Some(b) => b,
            None => return,
        };
        let mut c = body.walk();
        for child in body.named_children(&mut c) {
            if child.kind() == "field_declaration" {
                let (line, col, t) = line_of(child, src);
                hits.push(Hit::new(path, line, col, Kind::Def, t));
            }
        }
    });
}

/// Literal substring fallback with the same output contract. No regex in v1 — exact,
/// predictable, zero false-positive surprises.
fn grep(src: &[u8], path: &str, pat: &str, hits: &mut Vec<Hit>) {
    let s = std::str::from_utf8(src).unwrap_or("");
    for (i, raw) in s.lines().enumerate() {
        if let Some(col) = raw.find(pat) {
            hits.push(Hit::new(path, i + 1, col + 1, Kind::Grep, src_line(src, i)));
        }
    }
}
