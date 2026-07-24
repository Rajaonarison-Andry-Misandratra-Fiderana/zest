//! The AST search engine. One tree-sitter-c parse per file; structural matching for
//! every command. No text predicates — captures are compared in Rust, which keeps
//! the queries trivial and the matching exact (no regex false positives).
//!
//! Performance: the query for a command is compiled ONCE (`prepare`) and shared
//! across worker threads, and each thread reuses a single `Parser` (thread-local)
//! instead of recreating one per file. `grep` skips parsing entirely.

use crate::model::{Hit, Kind, Opts};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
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
    Show(String),
    Bundle(Vec<String>),
    Dispatch(String),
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
        Cmd::Defs(_) | Cmd::Sig(_) | Cmd::Show(_) | Cmd::Bundle(_) => DEFS_Q,
        Cmd::Refs(_) | Cmd::Dispatch(_) => REFS_Q,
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
        Cmd::Show(name) => show(q, root, bytes, path, name, &mut hits),
        Cmd::Bundle(names) => {
            for name in names {
                show(q, root, bytes, path, name, &mut hits);
            }
        }
        Cmd::Dispatch(name) => dispatch(q, root, bytes, path, name, &mut hits),
        Cmd::Grep(_) => unreachable!(),
    }
    hits
}

// ── helpers ────────────────────────────────────────────────────────────────

fn text<'a>(n: Node, src: &'a [u8]) -> &'a str {
    n.utf8_text(src).unwrap_or("")
}

/// Collapse all whitespace, so `a->b . c` and `a->b.c` compare equal.
fn strip_ws(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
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
        // Match either the LEAF written symbol (`veilwin`) OR the full access path as
        // typed (`G.veilwin`, `c->animation.action`) — whitespace-insensitive. A query
        // containing `.`/`->`/`[` is treated as a path; a bare name matches the leaf.
        let leaf = base_ident(lhs, src).map(|(_, s)| s);
        let full = strip_ws(text(lhs, src));
        let want = strip_ws(name);
        let matched = leaf.as_deref() == Some(name) || full == want;
        if !matched {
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

/// `show <F>` — the verbatim, line-numbered body of a symbol. Kills the follow-up
/// Read after a `defs`: pith already knows the node bounds, so it just prints them.
/// Prefers a real definition (with body) over a bare prototype.
fn show(q: &Query, root: Node, src: &[u8], path: &str, name: &str, hits: &mut Vec<Hit>) {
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
        let outer = hit_cap.map(|c| c.node).unwrap_or(decl);
        let is_proto = hit_cap
            .map(|c| query.capture_names()[c.index as usize] == "proto")
            .unwrap_or(false);
        let block = line_numbered(outer, src);
        let sp = outer.start_position();
        hits.push(Hit {
            path: path.into(),
            line: sp.row + 1,
            col: sp.column + 1,
            kind: Kind::Show,
            text: block,
            extra: None,
            rank: if is_proto { 1 } else { 0 },
        });
    });
}

/// Render a node's source as `\t`-indented, line-numbered text (like `Read`), capped
/// so one giant function can't blow the budget — the cap is announced inline.
fn line_numbered(node: Node, src: &[u8]) -> String {
    const MAX: usize = 400;
    let s = std::str::from_utf8(src).unwrap_or("");
    let start = node.start_position().row;
    let end = node.end_position().row;
    let mut out = String::new();
    let mut n = 0;
    for row in start..=end {
        if n >= MAX {
            out.push_str(&format!("… +{} more lines (body truncated)\n", end - start + 1 - MAX));
            break;
        }
        let line = s.lines().nth(row).unwrap_or("");
        out.push_str(&format!("{}\t{}\n", row + 1, line));
        n += 1;
    }
    out
}

/// `dispatch <F>` — every site where F is used AS A VALUE, not called: assigned to a
/// struct field / listener (`.notify = F`), passed as `&F`, stored in an ops table.
/// This is the indirect-dispatch wiring that both grep and a direct `callers` miss —
/// in a callback-heavy Wayland codebase it's where the real edge lives.
fn dispatch(q: &Query, root: Node, src: &[u8], path: &str, name: &str, hits: &mut Vec<Hit>) {
    run_q(q, root, src, |m, query| {
        let n = match cap(m, query, "id") {
            Some(n) => n,
            None => return,
        };
        if n.kind() != "identifier" || text(n, src) != name {
            return;
        }
        // Reject F where it is the callee of a direct call: `F(...)`.
        if let Some(p) = n.parent() {
            if p.kind() == "call_expression"
                && p.child_by_field_name("function").map(|f| f.id()) == Some(n.id())
            {
                return;
            }
            // Reject the definition/declaration name itself.
            if matches!(p.kind(), "function_declarator" | "init_declarator") {
                return;
            }
        }
        let (line, col, t) = line_of(n, src);
        // If it's a designated initializer (`.notify = F`), surface the field it wires.
        let extra = n
            .parent()
            .filter(|p| p.kind() == "initializer_pair")
            .and_then(|p| p.child_by_field_name("designator"))
            .map(|d| format!("wires {}", text(d, src).trim()));
        hits.push(Hit { extra, ..Hit::new(path, line, col, Kind::Dispatch, t) });
    });
}

// ── call graph (transitive: `path` and `impact`) ────────────────────────────

/// A whole-project direct-call graph, built in one pass. Edges are function→function
/// (a call_expression to a bare identifier, attributed to its enclosing function).
/// Indirect dispatch (`listener->notify()`) is NOT an edge here — use `dispatch` to
/// find those wiring points; `path` traversal is over resolvable direct calls only.
#[derive(Default)]
pub struct Graph {
    /// caller → (callee → representative call site)
    edges: HashMap<String, HashMap<String, (String, usize)>>,
    /// callee → callers (reverse, for `impact`)
    redges: HashMap<String, HashSet<String>>,
    /// function name → definition site
    pub defs: HashMap<String, (String, usize)>,
    /// functions that are tests or live in a test file (for coverage flagging)
    tests: HashSet<String>,
}

fn is_test_context(label: &str, fname: &str) -> bool {
    label.contains("/test") || label.contains("test/") || label.contains("_test.")
        || fname.starts_with("test_") || fname.starts_with("Test")
}

/// Build the call graph from `(label, source)` pairs. Single pass, thread-local parser.
pub fn build_graph(files: &[(String, String)]) -> Graph {
    let lang = tree_sitter_c::language();
    let defs_q = Query::new(&lang, DEFS_Q).expect("defs query");
    let calls_q = Query::new(&lang, CALLS_Q).expect("calls query");
    let mut g = Graph::default();

    for (label, src) in files {
        let bytes = src.as_bytes();
        let tree = match PARSER.with(|p| p.borrow_mut().parse(src, None)) {
            Some(t) => t,
            None => continue,
        };
        let root = tree.root_node();

        // definitions (functions only — the graph is over callable symbols)
        run_q(&defs_q, root, bytes, |m, query| {
            let is_fn = m
                .captures
                .iter()
                .any(|c| query.capture_names()[c.index as usize] == "fn");
            if !is_fn {
                return;
            }
            if let Some(decl) = cap(m, query, "decl") {
                if let Some((_, name)) = base_ident(decl, bytes) {
                    let line = decl.start_position().row + 1;
                    g.defs.entry(name.clone()).or_insert((label.clone(), line));
                    if is_test_context(label, &name) {
                        g.tests.insert(name);
                    }
                }
            }
        });

        // direct-call edges: callee attributed to its enclosing function
        run_q(&calls_q, root, bytes, |m, query| {
            let fnode = match cap(m, query, "fn") {
                Some(n) => n,
                None => return,
            };
            let callee = match fnode.kind() {
                "identifier" => text(fnode, bytes).to_string(),
                _ => return, // indirect / member calls are not direct edges
            };
            let call = cap(m, query, "call").unwrap_or(fnode);
            if let Some(caller) = enclosing_fn(call, bytes) {
                let site = (label.clone(), call.start_position().row + 1);
                g.edges
                    .entry(caller.clone())
                    .or_default()
                    .entry(callee.clone())
                    .or_insert(site);
                g.redges.entry(callee).or_default().insert(caller);
            }
        });
    }
    g
}

impl Graph {
    /// Shortest direct-call path from `a` to `b`, as the chain of function names plus
    /// the call site entering each hop. None if `b` is unreachable from `a`.
    pub fn path(&self, a: &str, b: &str) -> Option<Vec<(String, Option<(String, usize)>)>> {
        if a == b {
            return Some(vec![(a.to_string(), None)]);
        }
        let mut prev: HashMap<&str, &str> = HashMap::new();
        let mut q = VecDeque::new();
        q.push_back(a);
        prev.insert(a, a);
        while let Some(cur) = q.pop_front() {
            if let Some(callees) = self.edges.get(cur) {
                for next in callees.keys() {
                    if !prev.contains_key(next.as_str()) {
                        prev.insert(next, cur);
                        if next == b {
                            return Some(self.reconstruct(a, b, &prev));
                        }
                        q.push_back(next);
                    }
                }
            }
        }
        None
    }

    fn reconstruct(&self, a: &str, b: &str, prev: &HashMap<&str, &str>) -> Vec<(String, Option<(String, usize)>)> {
        let mut names = vec![b];
        let mut cur = b;
        while cur != a {
            cur = prev[cur];
            names.push(cur);
        }
        names.reverse();
        let mut out = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let site = if i == 0 {
                None
            } else {
                self.edges.get(names[i - 1]).and_then(|m| m.get(*name)).cloned()
            };
            out.push((name.to_string(), site));
        }
        out
    }

    /// Every function that transitively reaches `f` (reverse reachability), each with
    /// its shortest hop-distance. Plus whether any of them — or `f` — is a test.
    pub fn impact(&self, f: &str) -> (Vec<(String, usize)>, bool) {
        let mut seen: HashMap<&str, usize> = HashMap::new();
        let mut q = VecDeque::new();
        seen.insert(f, 0);
        q.push_back(f);
        while let Some(cur) = q.pop_front() {
            let d = seen[cur];
            if let Some(callers) = self.redges.get(cur) {
                for c in callers {
                    if !seen.contains_key(c.as_str()) {
                        seen.insert(c, d + 1);
                        q.push_back(c);
                    }
                }
            }
        }
        let covered = seen.keys().any(|k| self.tests.contains(*k));
        let mut out: Vec<(String, usize)> = seen
            .into_iter()
            .filter(|(_, d)| *d > 0)
            .map(|(k, d)| (k.to_string(), d))
            .collect();
        out.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        (out, covered)
    }

    pub fn def_site(&self, name: &str) -> Option<&(String, usize)> {
        self.defs.get(name)
    }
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
