//! The AST search engine — language-parametric. Every matcher takes a `Lang` and
//! consults it for the node-kind decisions that differ between grammars; the queries
//! themselves come from the language pack. Captures are compared in Rust (no text
//! predicates), so matching is exact.
//!
//! Performance: each command's query is compiled ONCE per language up front
//! (`prepare`), and every worker thread reuses a parser per language (thread-local).
//! `grep` skips parsing entirely.

use crate::lang::{self, Lang};
use crate::model::{Hit, Kind, Opts};
use rayon::prelude::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use tree_sitter::{Node, Parser, Query, QueryCursor, Tree};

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

impl Cmd {
    /// The query source for this command in a given language (None = no AST needed).
    fn query_src(&self, lang: Lang) -> Option<&'static str> {
        Some(match self {
            Cmd::Defs(_) | Cmd::Sig(_) | Cmd::Show(_) | Cmd::Bundle(_) => lang.defs_q(),
            Cmd::Refs(_) | Cmd::Dispatch(_) => lang.refs_q(),
            Cmd::Callers(_) | Cmd::Calls(_) => lang.calls_q(),
            Cmd::Writes(_) => lang.writes_q(),
            Cmd::Members(_) => lang.members_q(),
            Cmd::Grep(_) => return None,
        })
    }
}

thread_local! {
    /// One parser per (thread, language). Reused across every file the thread handles.
    static PARSERS: RefCell<HashMap<Lang, Parser>> = RefCell::new(HashMap::new());
}

pub(crate) fn parse_with(lang: Lang, src: &str) -> Option<Tree> {
    PARSERS.with(|m| {
        let mut m = m.borrow_mut();
        let p = m.entry(lang).or_insert_with(|| {
            let mut p = Parser::new();
            p.set_language(&lang.ts_language()).expect("load grammar");
            p
        });
        p.parse(src, None)
    })
}

/// A command with its query compiled once per language. Shared by reference across
/// the worker pool.
pub struct Prepared {
    pub cmd: Cmd,
    queries: HashMap<Lang, Query>,
    /// Compiled matcher for `grep --regex`. `None` ⇒ literal substring search (the default).
    pub re: Option<regex::Regex>,
    /// Secondary query, per language. For `callers`: the refs query, so the same pass can
    /// also surface INDIRECT reach — sites where the fn is wired as a value (callback passed
    /// to an API, ops-table slot) rather than called directly. Empty for other commands.
    aux: HashMap<Lang, Query>,
}

impl Prepared {
    /// Compile the grep pattern as a regex, replacing the literal matcher. Call after
    /// `prepare*` when `--regex` is set. Returns the compile error for the CLI to report.
    pub fn with_regex(&mut self) -> Result<(), regex::Error> {
        if let Cmd::Grep(pat) = &self.cmd {
            self.re = Some(regex::Regex::new(pat)?);
        }
        Ok(())
    }
}

/// Compile the command's query for every language up front.
pub fn prepare(cmd: Cmd) -> Prepared {
    prepare_for(cmd, &Lang::ALL)
}

/// Compile only for the languages actually present — avoids paying the (non-trivial)
/// TypeScript/PHP grammar query-compile cost on a single-language repo.
pub fn prepare_for(cmd: Cmd, langs: &[Lang]) -> Prepared {
    let mut queries = HashMap::new();
    for &lang in langs {
        if let Some(src) = cmd.query_src(lang) {
            if let Ok(q) = Query::new(&lang.ts_language(), src) {
                queries.insert(lang, q);
            }
        }
    }
    // `callers` also wants the refs query, to fold in indirect (callback/ops-table) reach.
    let mut aux = HashMap::new();
    if matches!(cmd, Cmd::Callers(_)) {
        for &lang in langs {
            if let Ok(q) = Query::new(&lang.ts_language(), lang.refs_q()) {
                aux.insert(lang, q);
            }
        }
    }
    Prepared { cmd, queries, re: None, aux }
}

/// Search one already-read file (its `lang` decided from the path).
pub fn search_file(path: &str, src: &str, lang: Lang, prep: &Prepared, opts: &Opts) -> Vec<Hit> {
    let mut hits = Vec::new();

    if let Cmd::Grep(pat) = &prep.cmd {
        grep(src.as_bytes(), path, pat, prep.re.as_ref(), &mut hits);
        return hits;
    }

    // Substring pre-gate: an AST match for a named symbol requires that symbol to
    // appear LITERALLY in the source (identifiers aren't split). If the file doesn't
    // even contain the name's leaf token, no match is possible — skip the parse. This
    // is the dominant speedup on a symbol query (parse 2 files, not 300).
    if !cmd_gate(&prep.cmd, src) {
        return hits;
    }

    let tree = match parse_with(lang, src) {
        Some(t) => t,
        None => return hits,
    };
    let root = tree.root_node();
    let bytes = src.as_bytes();
    let q = match prep.queries.get(&lang) {
        Some(q) => q,
        None => return hits,
    };

    match &prep.cmd {
        Cmd::Defs(name) => defs(q, lang, root, bytes, path, name, &mut hits, false),
        Cmd::Sig(name) => defs(q, lang, root, bytes, path, name, &mut hits, true),
        Cmd::Refs(name) => refs(q, lang, root, bytes, path, name, &mut hits),
        Cmd::Callers(name) => {
            calls(q, lang, root, bytes, path, name, opts, true, &mut hits);
            // Fold in indirect reach: sites where the fn is passed as a value (callback to an
            // external API, ops-table slot) — grep-invisible, and the class of "callers: none"
            // that is actually reached at runtime. Tagged Kind::Dispatch, so they rank below
            // real callers but are never silently dropped.
            if let Some(aq) = prep.aux.get(&lang) {
                dispatch(aq, lang, root, bytes, path, name, &mut hits);
            }
        }
        Cmd::Calls(name) => calls(q, lang, root, bytes, path, name, opts, false, &mut hits),
        Cmd::Writes(name) => writes(q, lang, root, bytes, path, name, &mut hits),
        Cmd::Members(name) => members(q, lang, root, bytes, path, name, &mut hits),
        Cmd::Show(name) => show(q, lang, root, bytes, path, name, &mut hits),
        Cmd::Bundle(names) => {
            for name in names {
                show(q, lang, root, bytes, path, name, &mut hits);
            }
        }
        Cmd::Dispatch(name) => dispatch(q, lang, root, bytes, path, name, &mut hits),
        Cmd::Grep(_) => unreachable!(),
    }
    hits
}

// ── helpers ────────────────────────────────────────────────────────────────

fn text<'a>(n: Node, src: &'a [u8]) -> &'a str {
    n.utf8_text(src).unwrap_or("")
}

/// The trailing identifier token of a (possibly dotted/arrow) name: `g.field` → `field`,
/// `$this->last` → `last`, `foo` → `foo`. Any AST match for the name must contain this
/// token literally, so it's a safe superset gate.
fn leaf_token(name: &str) -> &str {
    match name.rfind(|c: char| !(c.is_alphanumeric() || c == '_')) {
        Some(i) => &name[i + 1..],
        None => name,
    }
}

/// Would this command possibly match `src`? A named-symbol command can only match if the
/// symbol's leaf token appears in the source text. Returns true (parse) when unsure.
fn cmd_gate(cmd: &Cmd, src: &str) -> bool {
    let hit = |n: &str| {
        let leaf = leaf_token(n);
        leaf.is_empty() || src.contains(leaf)
    };
    match cmd {
        Cmd::Bundle(names) => names.iter().any(|n| hit(n)),
        Cmd::Defs(n) | Cmd::Sig(n) | Cmd::Refs(n) | Cmd::Callers(n) | Cmd::Calls(n)
        | Cmd::Writes(n) | Cmd::Members(n) | Cmd::Show(n) | Cmd::Dispatch(n) => hit(n),
        Cmd::Grep(_) => true,
    }
}

fn strip_ws(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn line_of(n: Node, src: &[u8]) -> (usize, usize, String) {
    let sp = n.start_position();
    (sp.row + 1, sp.column + 1, src_line(src, sp.row))
}

fn src_line(src: &[u8], row: usize) -> String {
    let s = std::str::from_utf8(src).unwrap_or("");
    let t = s.lines().nth(row).unwrap_or("").trim();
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

/// The leaf identifier a node names or writes, descending through declarators/wrappers
/// and resolving member access to its field. Language decides what is a leaf, a member
/// access, and a wrapper.
fn base_ident<'a>(mut n: Node<'a>, src: &'a [u8], lang: Lang) -> Option<(Node<'a>, String)> {
    loop {
        let k = n.kind();
        if lang.is_leaf(k) {
            return Some((n, text(n, src).to_string()));
        }
        if let Some(f) = lang.member_field(n) {
            return Some((f, text(f, src).to_string()));
        }
        if lang.is_wrapper(k) {
            n = n
                .child_by_field_name("declarator")
                .or_else(|| n.child_by_field_name("name"))
                .or_else(|| n.child_by_field_name("argument"))
                .or_else(|| n.child_by_field_name("value"))
                .or_else(|| n.named_child(0))?;
        } else {
            return None;
        }
    }
}

/// Name of the nearest enclosing named function/method of `n` (for `callers`). Handles
/// anonymous functions assigned to a variable (`const F = () => {}`).
fn enclosing_fn(n: Node, src: &[u8], lang: Lang) -> Option<String> {
    let mut cur = n.parent();
    while let Some(p) = cur {
        if lang.is_def_kind(p.kind()) {
            if let Some(nm) = def_name_node(p, lang) {
                if let Some((_, s)) = base_ident(nm, src, lang) {
                    return Some(s);
                }
            }
            if matches!(p.kind(), "arrow_function" | "function_expression") {
                if let Some(vd) = p.parent().filter(|q| q.kind() == "variable_declarator") {
                    if let Some(nm) = vd.child_by_field_name("name") {
                        if let Some((_, s)) = base_ident(nm, src, lang) {
                            return Some(s);
                        }
                    }
                }
            }
        }
        cur = p.parent();
    }
    None
}

// ── commands ───────────────────────────────────────────────────────────────

// Wide on purpose: this is the inner extraction loop, called once per file per thread.
// Bundling the arguments into a struct would mean building that struct per file for no
// gain — every field is already borrowed from the caller's frame.
#[allow(clippy::too_many_arguments)]
fn defs(q: &Query, lang: Lang, root: Node, src: &[u8], path: &str, name: &str, hits: &mut Vec<Hit>, sig: bool) {
    let kind = if sig { Kind::Sig } else { Kind::Def };
    run_q(q, root, src, |m, query| {
        let decl = match cap(m, query, "decl") {
            Some(n) => n,
            None => return,
        };
        let (_, got) = match base_ident(decl, src, lang) {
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
        let rank = if is_proto { 1 } else { 0 };
        if sig {
            emit_sig(path, outer, src, rank, hits);
        } else {
            let (line, col, t) = line_of(outer, src);
            hits.push(Hit { path: path.into(), line, col, kind, text: t, extra: None, rank });
        }
    });
}

/// The FULL doc block attached to `node`: every CONSECUTIVE comment sibling directly
/// above it, in source order, with the comment leaders stripped and the line structure
/// preserved. Attributes between the doc and the item (`#[derive(…)]`, a decorator) are
/// stepped over.
///
/// This is what `emit_sig` flattens into the one-line `Hit.extra`, and what a doc
/// consumer wants whole: a Rust `///` block is N separate `line_comment` siblings, so
/// reading only the nearest one loses the entire description.
pub fn doc_block(node: Node, src: &[u8]) -> Option<String> {
    // Python (and any grammar that documents from the INSIDE) puts the doc in the
    // body's first statement, not in comments above the definition. Looking only at
    // preceding siblings reported every documented Python function as undocumented.
    if let Some(d) = inner_docstring(node, src) {
        return Some(d);
    }
    let mut parts: Vec<String> = Vec::new();
    let mut cur = node;
    while let Some(prev) = cur.prev_sibling() {
        if lang::is_attr_kind(prev.kind()) {
            cur = prev;
            continue;
        }
        if !lang::is_comment_kind(prev.kind()) {
            break;
        }
        // Adjacent only: a blank line ends the block, so an unrelated comment further up
        // is never absorbed into this symbol's doc.
        if cur.start_position().row.saturating_sub(prev.end_position().row) > 1 {
            break;
        }
        parts.push(text(prev, src).trim_end().to_string());
        cur = prev;
    }
    if parts.is_empty() {
        return None;
    }
    parts.reverse();
    let cleaned = strip_doc_leaders(&parts.join("\n"));
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// A docstring written INSIDE the definition: the first statement of the body is a
/// bare string literal. That is Python's whole doc convention (PEP 257), and the same
/// shape covers a module docstring. Quotes and the common leading indentation are
/// stripped so the text reads like any other doc block.
fn inner_docstring(node: Node, src: &[u8]) -> Option<String> {
    if !matches!(node.kind(), "function_definition" | "class_definition" | "module") {
        return None;
    }
    let body = if node.kind() == "module" { node } else { node.child_by_field_name("body")? };
    let first = body.named_child(0)?;
    let expr = if first.kind() == "expression_statement" { first.named_child(0)? } else { return None };
    if expr.kind() != "string" {
        return None;
    }
    let raw = text(expr, src);
    let inner = raw
        .trim_start_matches('r')
        .trim_start_matches('b')
        .trim_start_matches("\"\"\"")
        .trim_start_matches("'''")
        .trim_end_matches("\"\"\"")
        .trim_end_matches("'''")
        .trim_matches('"')
        .trim_matches('\'');
    let cleaned: Vec<&str> = inner.lines().map(|l| l.trim_end()).collect();
    let out = cleaned.join("\n");
    let out = out.trim_matches('\n').to_string();
    if out.trim().is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Strip comment syntax from a raw doc block: `///` `//!` `//` `/**` `/*!` `/*` `*/` and
/// the leading `*` of a boxed block. Blank lines inside are kept (they are paragraph
/// breaks); leading/trailing blank lines are dropped.
fn strip_doc_leaders(raw: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in raw.lines() {
        let mut l = line.trim();
        for open in ["/**", "/*!", "/*"] {
            if let Some(r) = l.strip_prefix(open) {
                l = r.trim_start();
                break;
            }
        }
        if let Some(r) = l.strip_suffix("*/") {
            l = r.trim_end();
        }
        for lead in ["///", "//!", "//"] {
            if let Some(r) = l.strip_prefix(lead) {
                l = r;
                break;
            }
        }
        // Boxed-block continuation: `* text`. A bare `*` is an empty line, and `**bold**`
        // must survive, so only a `*` followed by space (or nothing) is a leader.
        if l.trim_start() == "*" {
            l = "";
        } else if let Some(r) = l.trim_start().strip_prefix("* ") {
            l = r;
        }
        // Exactly ONE space after the leader — the conventional separator. Dropping only
        // one keeps relative indentation, so an indented code block inside a doc survives.
        if let Some(r) = l.strip_prefix(' ') {
            l = r;
        }
        out.push(l.trim_end().to_string());
    }
    while out.first().map(|l| l.is_empty()).unwrap_or(false) {
        out.remove(0);
    }
    while out.last().map(|l| l.is_empty()).unwrap_or(false) {
        out.pop();
    }
    out.join("\n")
}

fn emit_sig(path: &str, node: Node, src: &[u8], rank: u8, hits: &mut Vec<Hit>) {
    let start = node.start_byte();
    let end = body_of(node).map(|b| b.start_byte()).unwrap_or_else(|| node.end_byte());
    let raw = std::str::from_utf8(&src[start..end.max(start)]).unwrap_or("");
    let mut sig_txt: String = raw.trim().replace('\n', " ").split_whitespace().collect::<Vec<_>>().join(" ");
    if sig_txt.len() > 240 {
        sig_txt.truncate(240);
        sig_txt.push('…');
    }
    // One-line flattened form for the hit contract (`pith sig`, `brief`, magnus). The
    // full multi-line block is available separately via `doc_block`.
    let doc = doc_block(node, src).map(|d| {
        let c = d.replace('\n', " ").split_whitespace().collect::<Vec<_>>().join(" ");
        if c.len() > 200 { format!("{}…", &c[..200]) } else { c }
    });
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

fn refs(q: &Query, _lang: Lang, root: Node, src: &[u8], path: &str, name: &str, hits: &mut Vec<Hit>) {
    run_q(q, root, src, |m, query| {
        if let Some(n) = cap(m, query, "id") {
            if text(n, src) == name {
                let (line, col, t) = line_of(n, src);
                hits.push(Hit::new(path, line, col, Kind::Ref, t));
            }
        }
    });
}

#[allow(clippy::too_many_arguments)] // same inner-loop reasoning as `defs` above.
fn calls(q: &Query, lang: Lang, root: Node, src: &[u8], path: &str, name: &str, opts: &Opts, caller_mode: bool, hits: &mut Vec<Hit>) {
    run_q(q, root, src, |m, query| {
        let fnode = match cap(m, query, "fn") {
            Some(n) => n,
            None => return,
        };
        let target = if lang.is_leaf(fnode.kind()) {
            text(fnode, src).to_string()
        } else if let Some(f) = lang.member_field(fnode) {
            text(f, src).to_string()
        } else {
            return;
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
        let extra = if caller_mode { enclosing_fn(call, src, lang).map(|f| format!("in {}()", f)) } else { None };
        let kind = if caller_mode { Kind::Caller } else { Kind::Call };
        hits.push(Hit { extra, ..Hit::new(path, line, col, kind, t) });
    });
}

fn writes(q: &Query, lang: Lang, root: Node, src: &[u8], path: &str, name: &str, hits: &mut Vec<Hit>) {
    run_q(q, root, src, |m, query| {
        let lhs = match cap(m, query, "lhs") {
            Some(n) => n,
            None => return,
        };
        // Match the leaf written symbol OR the full access path as typed
        // (`g.field`, `$this->x`, `c->animation.action`), whitespace-insensitive.
        let leaf = base_ident(lhs, src, lang).map(|(_, s)| s);
        let full = strip_ws(text(lhs, src));
        let want = strip_ws(name);
        if leaf.as_deref() != Some(name) && full != want {
            return;
        }
        let w = cap(m, query, "w").unwrap_or(lhs);
        let (line, col, t) = line_of(w, src);
        hits.push(Hit::new(path, line, col, Kind::Write, t));
    });
}

fn members(q: &Query, lang: Lang, root: Node, src: &[u8], path: &str, name: &str, hits: &mut Vec<Hit>) {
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
            if lang.is_member_child(child.kind()) {
                let (line, col, t) = line_of(child, src);
                hits.push(Hit::new(path, line, col, Kind::Def, t));
            }
        }
    });
}

fn show(q: &Query, lang: Lang, root: Node, src: &[u8], path: &str, name: &str, hits: &mut Vec<Hit>) {
    run_q(q, root, src, |m, query| {
        let decl = match cap(m, query, "decl") {
            Some(n) => n,
            None => return,
        };
        let (_, got) = match base_ident(decl, src, lang) {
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

fn line_numbered(node: Node, src: &[u8]) -> String {
    const MAX: usize = 400;
    let s = std::str::from_utf8(src).unwrap_or("");
    let start = node.start_position().row;
    let end = node.end_position().row;
    // Split ONCE. `lines().nth(row)` inside this loop rescanned the whole file for every
    // line of the body: a 400-line function in a 5000-line file cost two million lines
    // of scanning to print four hundred.
    let all: Vec<&str> = s.lines().collect();
    let mut out = String::new();
    for (n, row) in (start..=end).enumerate() {
        if n >= MAX {
            out.push_str(&format!("… +{} more lines (body truncated)\n", end - start + 1 - MAX));
            break;
        }
        out.push_str(&format!("{}\t{}\n", row + 1, all.get(row).copied().unwrap_or("")));
    }
    out
}

/// True when `n` (a leaf identifier) is the NAME BEING DEFINED, not a value-use: a
/// function/def name, a declarator, or the trailing name of a path-qualified definition
/// (`Ret Class::m(){…}` in C++, `T::f` in Rust). Such a site is a definition, never
/// callback wiring — so `dispatch` and the reachability-root collector both skip it.
fn is_definition_name(n: Node, lang: Lang) -> bool {
    let p = match n.parent() {
        Some(p) => p,
        None => return false,
    };
    if lang.is_def_kind(p.kind()) && def_name_node(p, lang).map(|c| c.id()) == Some(n.id()) {
        return true;
    }
    if matches!(p.kind(), "function_declarator" | "init_declarator" | "variable_declarator")
        && p.child_by_field_name("declarator").or_else(|| p.child_by_field_name("name")).map(|c| c.id()) == Some(n.id())
    {
        return true;
    }
    // Path-qualified definition name: parent is a qualified/scoped identifier that is
    // itself the declarator of a function_declarator (an out-of-line method definition).
    if matches!(p.kind(), "qualified_identifier" | "scoped_identifier")
        && p.child_by_field_name("name").map(|c| c.id()) == Some(n.id())
    {
        if let Some(gp) = p.parent() {
            return gp.kind() == "function_declarator" && gp.child_by_field_name("declarator").map(|c| c.id()) == Some(p.id());
        }
    }
    false
}

fn dispatch(q: &Query, lang: Lang, root: Node, src: &[u8], path: &str, name: &str, hits: &mut Vec<Hit>) {
    run_q(q, root, src, |m, query| {
        // PHP string-name callback wiring: `schedule("on_tick")`. The `@str` capture is a
        // string_content node whose text is the bare function name (no quotes) — surface it
        // as a dispatch site so `dispatch` agrees with the reachability roots.
        if let Some(s) = cap(m, query, "str") {
            if text(s, src) == name {
                let (line, col, t) = line_of(s, src);
                hits.push(Hit::new(path, line, col, Kind::Dispatch, t));
            }
            return;
        }
        let n = match cap(m, query, "id") {
            Some(n) => n,
            None => return,
        };
        if !lang.is_leaf(n.kind()) || text(n, src) != name {
            return;
        }
        // Reject F where it is CALLED (direct call), or is the definition's own name.
        if lang.is_callee(n) || is_definition_name(n, lang) {
            return;
        }
        let (line, col, t) = line_of(n, src);
        // Designated/keyed initializer → surface the field being wired.
        let extra = n
            .parent()
            .filter(|p| matches!(p.kind(), "initializer_pair" | "pair"))
            .and_then(|p| p.child_by_field_name("designator").or_else(|| p.child_by_field_name("key")))
            .map(|d| format!("wires {}", text(d, src).trim()));
        hits.push(Hit { extra, ..Hit::new(path, line, col, Kind::Dispatch, t) });
    });
}

/// Literal (default) or regex (`re` set) line search. Same output contract either way:
/// one hit per matching line, col at the match start.
fn grep(src: &[u8], path: &str, pat: &str, re: Option<&regex::Regex>, hits: &mut Vec<Hit>) {
    let s = std::str::from_utf8(src).unwrap_or("");
    for (i, raw) in s.lines().enumerate() {
        let col = match re {
            Some(re) => re.find(raw).map(|m| m.start()),
            None => raw.find(pat),
        };
        if let Some(col) = col {
            hits.push(Hit::new(path, i + 1, col + 1, Kind::Grep, src_line(src, i)));
        }
    }
}

// ── symbol location (shared by verify / apply / history) ────────────────────

/// Where a symbol is defined, with the byte ranges needed to edit it safely.
pub struct DefLoc {
    pub path: String,
    pub start_byte: usize,
    pub end_byte: usize,             // the whole definition node
    pub body: Option<(usize, usize)>, // the body node span (`{ … }`), if any
    pub start_line: usize,
    pub end_line: usize,
    pub is_proto: bool,
}

/// Every definition site of `name` across the given files, with exact byte + line
/// ranges. The ground-truth locator: `verify` uses it to confirm a symbol exists,
/// `apply` to splice a new body, `history` to git-log the symbol's lines.
pub fn locate_symbol(files: &[(String, String, Lang)], name: &str) -> Vec<DefLoc> {
    let mut defs_qs: HashMap<Lang, Query> = HashMap::new();
    for &lang in &Lang::ALL {
        if let Ok(q) = Query::new(&lang.ts_language(), lang.defs_q()) {
            defs_qs.insert(lang, q);
        }
    }
    let leaf = leaf_token(name);
    // Parse in parallel; each file yields its own DefLoc list, then flatten + sort.
    let mut out: Vec<DefLoc> = files
        .par_iter()
        .flat_map_iter(|(label, src, lang)| {
            let mut local: Vec<DefLoc> = Vec::new();
            // Same substring pre-gate as search: a definition of `name` must contain its
            // leaf token literally — skip the parse otherwise.
            if !leaf.is_empty() && !src.contains(leaf) {
                return local.into_iter();
            }
            let bytes = src.as_bytes();
            let dq = match defs_qs.get(lang) {
                Some(q) => q,
                None => return local.into_iter(),
            };
            let tree = match parse_with(*lang, src) {
                Some(t) => t,
                None => return local.into_iter(),
            };
            run_q(dq, tree.root_node(), bytes, |m, query| {
                let decl = match cap(m, query, "decl") {
                    Some(n) => n,
                    None => return,
                };
                let got = match base_ident(decl, bytes, *lang) {
                    Some((_, s)) => s,
                    None => return,
                };
                if got != name {
                    return;
                }
                let hit_cap = m.captures.iter().find(|c| query.capture_names()[c.index as usize] != "decl");
                let outer = hit_cap.map(|c| c.node).unwrap_or(decl);
                let is_proto = hit_cap.map(|c| query.capture_names()[c.index as usize] == "proto").unwrap_or(false);
                let body = body_of(outer).map(|b| (b.start_byte(), b.end_byte()));
                local.push(DefLoc {
                    path: label.clone(),
                    start_byte: outer.start_byte(),
                    end_byte: outer.end_byte(),
                    body,
                    start_line: outer.start_position().row + 1,
                    end_line: outer.end_position().row + 1,
                    is_proto,
                });
            });
            local.into_iter()
        })
        .collect();
    // Real definitions before prototypes; then by site for a deterministic order.
    out.sort_by(|a, b| a.is_proto.cmp(&b.is_proto).then_with(|| a.path.cmp(&b.path)).then_with(|| a.start_line.cmp(&b.start_line)));
    out
}

/// A symbol's documentation-relevant facts, gathered in one parse: where it is, its
/// full signature, its WHOLE doc block (not the flattened one-liner `Hit.extra` carries)
/// and its parameter names.
///
/// This is what a doc consumer needs and what `sig` deliberately withholds: `sig` is
/// budget-shaped for an agent scanning many hits, this is depth-shaped for one symbol.
pub struct SymbolDoc {
    pub name: String,
    pub path: String,
    pub line: usize,
    pub sig: String,
    pub doc: Option<String>,
    pub params: Vec<String>,
    pub is_proto: bool,
    /// Is THIS definition public, by its own language's rule? Per-site, unlike the
    /// graph's name-keyed `exported_names`: two modules can each define `run`, one
    /// public and one private, and only the site knows which is which.
    pub exported: bool,
}

/// Every definition site of `name` with its full doc block and parameter list.
/// Real definitions first, prototypes after (same order as `locate_symbol`), so the
/// caller can just take the first. Empty = no such definition.
pub fn symbol_doc(files: &[(String, String, Lang)], name: &str) -> Vec<SymbolDoc> {
    let mut defs_qs: HashMap<Lang, Query> = HashMap::new();
    for &lang in &Lang::ALL {
        if let Ok(q) = Query::new(&lang.ts_language(), lang.defs_q()) {
            defs_qs.insert(lang, q);
        }
    }
    let leaf = leaf_token(name);
    let mut out: Vec<SymbolDoc> = files
        .par_iter()
        .flat_map_iter(|(label, src, lang)| {
            let mut local: Vec<SymbolDoc> = Vec::new();
            if !leaf.is_empty() && !src.contains(leaf) {
                return local.into_iter();
            }
            let bytes = src.as_bytes();
            let dq = match defs_qs.get(lang) {
                Some(q) => q,
                None => return local.into_iter(),
            };
            let tree = match parse_with(*lang, src) {
                Some(t) => t,
                None => return local.into_iter(),
            };
            run_q(dq, tree.root_node(), bytes, |m, query| {
                let decl = match cap(m, query, "decl") {
                    Some(n) => n,
                    None => return,
                };
                if base_ident(decl, bytes, *lang).map(|(_, s)| s).as_deref() != Some(name) {
                    return;
                }
                let hit_cap = m.captures.iter().find(|c| query.capture_names()[c.index as usize] != "decl");
                let outer = hit_cap.map(|c| c.node).unwrap_or(decl);
                let is_proto = hit_cap.map(|c| query.capture_names()[c.index as usize] == "proto").unwrap_or(false);
                local.push(SymbolDoc {
                    name: name.to_string(),
                    path: label.clone(),
                    line: outer.start_position().row + 1,
                    sig: signature_of(outer, bytes),
                    doc: doc_block(outer, bytes),
                    params: params_of(outer, bytes, *lang),
                    is_proto,
                    exported: is_exported(outer, *lang, name),
                });
            });
            local.into_iter()
        })
        .collect();
    out.sort_by(|a, b| a.is_proto.cmp(&b.is_proto).then_with(|| a.path.cmp(&b.path)).then_with(|| a.line.cmp(&b.line)));
    out
}

/// EVERY definition in the file set with its doc block and parameters, in ONE parallel
/// walk.
///
/// `symbol_doc` answers about one name and re-walks the tree to do it. Anything that
/// asks about the whole public surface — "which exported symbols have no doc", "which
/// doc blocks name a parameter that is gone" — would otherwise call it once per symbol
/// and re-parse the repo hundreds of times. This is the same work, done once.
pub fn all_symbol_docs(files: &[(String, String, Lang)]) -> Vec<SymbolDoc> {
    let mut defs_qs: HashMap<Lang, Query> = HashMap::new();
    for &lang in &Lang::ALL {
        if let Ok(q) = Query::new(&lang.ts_language(), lang.defs_q()) {
            defs_qs.insert(lang, q);
        }
    }
    let mut out: Vec<SymbolDoc> = files
        .par_iter()
        .flat_map_iter(|(label, src, lang)| {
            let mut local: Vec<SymbolDoc> = Vec::new();
            let bytes = src.as_bytes();
            let dq = match defs_qs.get(lang) {
                Some(q) => q,
                None => return local.into_iter(),
            };
            let tree = match parse_with(*lang, src) {
                Some(t) => t,
                None => return local.into_iter(),
            };
            run_q(dq, tree.root_node(), bytes, |m, query| {
                let decl = match cap(m, query, "decl") {
                    Some(n) => n,
                    None => return,
                };
                let name = match base_ident(decl, bytes, *lang) {
                    Some((_, s)) => s,
                    None => return,
                };
                let hit_cap = m.captures.iter().find(|c| query.capture_names()[c.index as usize] != "decl");
                let outer = hit_cap.map(|c| c.node).unwrap_or(decl);
                let is_proto = hit_cap.map(|c| query.capture_names()[c.index as usize] == "proto").unwrap_or(false);
                local.push(SymbolDoc {
                    exported: is_exported(outer, *lang, &name),
                    name,
                    path: label.clone(),
                    line: outer.start_position().row + 1,
                    sig: signature_of(outer, bytes),
                    doc: doc_block(outer, bytes),
                    params: params_of(outer, bytes, *lang),
                    is_proto,
                });
            });
            local.into_iter()
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.line.cmp(&b.line)));
    out
}

/// Parameter NAMES of a definition node, in declaration order. Each parameter is
/// resolved through `base_ident`, so a C declarator (`int *buf[]`) yields `buf` and a
/// Rust pattern (`mut n: usize`) yields `n`. Empty for a symbol that takes none — or
/// that isn't a function at all (a struct, a const).
fn params_of(node: Node, src: &[u8], lang: Lang) -> Vec<String> {
    // C/C++ hang the parameter list off the declarator, not the definition node.
    let plist = node
        .child_by_field_name("parameters")
        .or_else(|| {
            node.child_by_field_name("declarator")
                .and_then(|d| d.child_by_field_name("parameters"))
        })
        .or_else(|| find_child_kind(node, &["parameter_list", "parameters", "formal_parameters", "function_value_parameters"]));
    let plist = match plist {
        Some(p) => p,
        None => return Vec::new(),
    };
    let mut out = Vec::new();
    let mut c = plist.walk();
    for child in plist.named_children(&mut c) {
        // The declaring half of the parameter, by grammar: Rust/TS `pattern`, C/C++
        // `declarator`, PHP `name`. Resolving the FIELD first matters — a plain
        // descendant scan would return the TYPE of `MyStruct *p` instead of `p`.
        let target = child
            .child_by_field_name("pattern")
            .or_else(|| child.child_by_field_name("declarator"))
            .or_else(|| child.child_by_field_name("name"))
            .unwrap_or(child);
        let name = base_ident(target, src, lang)
            .map(|(_, n)| n)
            .or_else(|| first_ident(target, src));
        // `...`, and anything else that declares no name, yields nothing.
        if let Some(n) = name {
            if !n.is_empty() && n != "self" && !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

/// First value-position identifier at or under `n`, in source order. Type identifiers
/// are excluded on purpose: this runs on the declaring half of a parameter, where a
/// `type_identifier` would be a leftover of the type, never the parameter's name.
fn first_ident(n: Node, src: &[u8]) -> Option<String> {
    if matches!(n.kind(), "identifier" | "name" | "field_identifier" | "property_identifier" | "shorthand_property_identifier") {
        return Some(text(n, src).to_string());
    }
    let mut c = n.walk();
    for child in n.named_children(&mut c) {
        if let Some(found) = first_ident(child, src) {
            return Some(found);
        }
    }
    None
}

/// First descendant (depth ≤ 2) whose kind is one of `kinds` — the fallback for grammars
/// that don't expose the parameter list under a named field.
fn find_child_kind<'a>(node: Node<'a>, kinds: &[&str]) -> Option<Node<'a>> {
    let mut c = node.walk();
    for child in node.named_children(&mut c) {
        if kinds.contains(&child.kind()) {
            return Some(child);
        }
        let mut c2 = child.walk();
        for g in child.named_children(&mut c2) {
            if kinds.contains(&g.kind()) {
                return Some(g);
            }
        }
    }
    None
}

/// The body node of a definition. Nearly every grammar exposes it as the `body` field;
/// tree-sitter-kotlin names no fields at all, so fall back to the kinds that ARE a body
/// there. Without this a Kotlin signature is the whole function, and `big` sees no
/// function definition anywhere in a Kotlin tree.
fn body_of<'a>(node: Node<'a>) -> Option<Node<'a>> {
    node.child_by_field_name("body")
        .or_else(|| find_child_kind(node, &["function_body", "class_body", "enum_class_body", "statements"]))
}

/// The name node of a definition. Same story as `body_of`: a field almost everywhere, and
/// in Kotlin the declaration's own first leaf child. Restricted to Kotlin on purpose —
/// in a lambda-bearing grammar the first leaf child of an ANONYMOUS definition is its
/// first parameter, which would then be reported as the enclosing function's name.
fn def_name_node<'a>(p: Node<'a>, lang: Lang) -> Option<Node<'a>> {
    p.child_by_field_name("name").or_else(|| p.child_by_field_name("declarator")).or_else(|| {
        (lang == Lang::Kt)
            .then(|| (0..p.named_child_count()).filter_map(|i| p.named_child(i)).find(|c| lang.is_leaf(c.kind())))
            .flatten()
    })
}

/// The declaration text of `node` with its body cut off — the same slice `emit_sig`
/// shows, whitespace-collapsed but NOT truncated (a doc consumer wants the whole
/// signature, including a long generic bound).
fn signature_of(node: Node, src: &[u8]) -> String {
    let start = node.start_byte();
    let end = body_of(node).map(|b| b.start_byte()).unwrap_or_else(|| node.end_byte());
    std::str::from_utf8(&src[start..end.max(start)])
        .unwrap_or("")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// One symbol found by `find_symbols` — name, its kind (fn/field/macro/enum/…), site.
pub struct SymHit {
    pub name: String,
    pub kind: String,
    pub path: String,
    pub line: usize,
}

/// Every DEFINED symbol whose name matches `needle`, across all files, using the broad
/// `symbols_q` (functions, types, macros AND struct fields / enum constants / class
/// properties). `exact` = whole-name match; otherwise substring ("related symbols").
///
/// This is the false-negative backstop: `verify exists`/magnus consult it so a real
/// field or enumerator is never reported "hallucinated", and a near-miss name surfaces
/// its true neighbours instead of a blunt "not found". Deterministic (sorted).
pub fn find_symbols(files: &[(String, String, Lang)], needle: &str, exact: bool) -> Vec<SymHit> {
    let mut qs: HashMap<Lang, Query> = HashMap::new();
    for &lang in &Lang::ALL {
        if let Ok(q) = Query::new(&lang.ts_language(), lang.symbols_q()) {
            qs.insert(lang, q);
        }
    }
    let leaf = leaf_token(needle);
    // Parse + match files in parallel (the expensive part), each producing its own hits
    // with a local dedup; collisions only occur within a file (same name+line twice), so
    // no shared state is needed. Flatten, then sort for a deterministic result.
    let mut out: Vec<SymHit> = files
        .par_iter()
        .flat_map_iter(|(label, src, lang)| {
            let mut local: Vec<SymHit> = Vec::new();
            // Substring pre-gate: any matching symbol name must contain the leaf literally.
            if !leaf.is_empty() && !src.contains(leaf) {
                return local.into_iter();
            }
            let q = match qs.get(lang) {
                Some(q) => q,
                None => return local.into_iter(),
            };
            let tree = match parse_with(*lang, src) {
                Some(t) => t,
                None => return local.into_iter(),
            };
            let bytes = src.as_bytes();
            let mut seen: HashSet<(String, usize)> = HashSet::new();
            run_q(q, tree.root_node(), bytes, |m, query| {
                let decl = match cap(m, query, "decl") {
                    Some(n) => n,
                    None => return,
                };
                let got = match base_ident(decl, bytes, *lang) {
                    Some((_, s)) => s,
                    None => return,
                };
                let hit = if exact { got == needle } else { got.contains(needle) };
                if !hit {
                    return;
                }
                let kind = m
                    .captures
                    .iter()
                    .find(|c| query.capture_names()[c.index as usize] != "decl")
                    .map(|c| query.capture_names()[c.index as usize])
                    .unwrap_or("symbol")
                    .to_string();
                let line = decl.start_position().row + 1;
                if seen.insert((got.clone(), line)) {
                    local.push(SymHit { name: got, kind, path: label.clone(), line });
                }
            });
            local.into_iter()
        })
        .collect();
    // Exact matches first, then by name / site — deterministic ordering.
    out.sort_by(|a, b| {
        (a.name != needle)
            .cmp(&(b.name != needle))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.line.cmp(&b.line))
    });
    out
}

/// One function definition with its extent — the input to `pith big`.
pub struct DefSize {
    pub name: String,
    pub path: String,
    pub line: usize,
    pub lines: usize,
}

/// Every function definition in the file set, with how many lines it spans.
///
/// The question this answers is "what is long here?", which is the one thing an agent
/// cannot get from a symbol query and ends up scripting awk for. Prototypes and
/// bodiless declarations are skipped — a 1-line prototype is not a finding.
pub fn find_all_defs(files: &[(String, String, Lang)]) -> Vec<DefSize> {
    let mut defs_qs: HashMap<Lang, Query> = HashMap::new();
    for &lang in &Lang::ALL {
        if let Ok(q) = Query::new(&lang.ts_language(), lang.defs_q()) {
            defs_qs.insert(lang, q);
        }
    }
    let mut out: Vec<DefSize> = files
        .par_iter()
        .flat_map_iter(|(label, src, lang)| {
            let mut local: Vec<DefSize> = Vec::new();
            let bytes = src.as_bytes();
            let dq = match defs_qs.get(lang) {
                Some(q) => q,
                None => return local.into_iter(),
            };
            let tree = match parse_with(*lang, src) {
                Some(t) => t,
                None => return local.into_iter(),
            };
            let mut seen: HashSet<(String, usize)> = HashSet::new();
            run_q(dq, tree.root_node(), bytes, |m, query| {
                let decl = match cap(m, query, "decl") {
                    Some(n) => n,
                    None => return,
                };
                let name = match base_ident(decl, bytes, *lang) {
                    Some((_, s)) => s,
                    None => return,
                };
                let hit_cap = m.captures.iter().find(|c| query.capture_names()[c.index as usize] != "decl");
                let outer = hit_cap.map(|c| c.node).unwrap_or(decl);
                let is_proto = hit_cap
                    .map(|c| query.capture_names()[c.index as usize] == "proto")
                    .unwrap_or(false);
                if is_proto || body_of(outer).is_none() {
                    return; // a declaration has no size worth reporting
                }
                let start = outer.start_position().row + 1;
                let end = outer.end_position().row + 1;
                if seen.insert((name.clone(), start)) {
                    local.push(DefSize {
                        name,
                        path: label.clone(),
                        line: start,
                        lines: end.saturating_sub(start) + 1,
                    });
                }
            });
            local.into_iter()
        })
        .collect();
    // Longest first; ties broken by site so the ordering is deterministic.
    out.sort_by(|a, b| {
        b.lines
            .cmp(&a.lines)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.line.cmp(&b.line))
    });
    out
}

/// Does `caller` contain a direct call to `callee`, and where? (for `verify calls`).
pub fn verify_call(files: &[(String, String, Lang)], caller: &str, callee: &str) -> Option<(String, usize)> {
    let g = build_graph(files);
    g.edges.get(caller).and_then(|m| m.get(callee)).cloned()
}

// ── call graph (transitive: `path` and `impact`) ────────────────────────────

/// A resolved call chain: each hop is the function's name plus the site of the call that
/// led to it (`None` for the first hop, which nothing called).
pub type CallChain = Vec<(String, Option<(String, usize)>)>;

/// A whole-project direct-call graph. Edges are function→function (a direct call
/// attributed to its enclosing function). Built per-file with each file's language.
#[derive(Default)]
pub struct Graph {
    edges: HashMap<String, HashMap<String, (String, usize)>>,
    redges: HashMap<String, HashSet<String>>,
    pub defs: HashMap<String, (String, usize)>,
    tests: HashSet<String>,
    /// Defined functions whose name is used somewhere AS A VALUE (a callback / function
    /// pointer) — reachability roots, since the event loop / caller of the pointer can
    /// invoke them without a direct call edge.
    value_referenced: HashSet<String>,
    /// Defined functions an explicit-visibility language marks as public API (`pub fn` in
    /// Rust, `export …` in JS/TS). Reachability roots: a library has no `main`, so its
    /// public surface is where reachability starts — without this, every exported function
    /// of a library reads as dead. NOT applied to C/C++/PHP, where external linkage is the
    /// default rather than a deliberate API marker.
    exported: HashSet<String>,
    /// name → the key(s) that name resolves to. A name defined ONCE keys itself, so the
    /// common case is an identity entry; a homonym (`run`, `main`, `parse`) gets one key
    /// per defining file. This map is what turns a name the caller typed into the node
    /// or nodes it can mean.
    by_name: HashMap<String, Vec<String>>,
    /// (caller key, callee key) of every call to a HOMONYM that its call site settled —
    /// a qualifier, an import or an include named exactly one definition. Proximity
    /// alone is a guess; these are not, so repo-scale views can count them.
    hinted: HashSet<(String, String)>,
    /// (definition path, line) → the build condition it sits behind. See `build_guard`.
    guards: HashMap<(String, usize), String>,
}

/// Node key for a symbol defined in `path`. A homonym is only distinguishable by WHERE
/// it is defined, so that is what the key carries; `\u{1}` cannot occur in an identifier
/// or a path component, so a key never collides with a plain name.
fn qualify(name: &str, path: &str) -> String {
    format!("{}\u{1}{}", name, path)
}

/// The plain symbol name inside a node key — what a human or a report should see.
pub fn name_of(key: &str) -> &str {
    key.split('\u{1}').next().unwrap_or(key)
}

/// How closely two paths sit in the tree: the number of leading components they share.
/// The whole of pith's scope model, and it is enough — a call to `run` from
/// `magnus/src/cli.rs` means magnus's `run`, not pith's, and the shared prefix says so.
fn proximity(a: &str, b: &str) -> usize {
    a.split('/').zip(b.split('/')).take_while(|(x, y)| x == y).count()
}

/// Attribute forms that mean "this function is a test", across the languages pith parses.
/// Matched against the lines directly above a definition, because that is where every one
/// of them sits and it costs no extra AST work.
const TEST_ATTRS: &[&str] = &[
    "#[test]", "#[tokio::test]", "#[async_std::test]", "#[rstest", "#[test_case",
    "#[bench]", "@Test", "[Test]", "[TestMethod]", "[Fact]", "[Theory]",
];

/// Does a test annotation sit directly above line `row` (1-based)?
///
/// Walks up past blank lines, comments and other attributes — `#[test]` is routinely
/// separated from its `fn` by `#[should_panic]` or a doc comment.
fn has_test_attr(lines: &[&str], row: usize) -> bool {
    let mut i = row.saturating_sub(1);
    let mut steps = 0;
    while i > 0 && steps < 6 {
        i -= 1;
        steps += 1;
        let l = lines[i].trim();
        if TEST_ATTRS.iter().any(|a| l.starts_with(a)) {
            return true;
        }
        if l.is_empty() || l.starts_with("//") || l.starts_with("#[") || l.starts_with('@') || l.starts_with('[') || l.starts_with("///") {
            continue;
        }
        return false;
    }
    false
}

/// The build condition a definition sits behind, if any — the reason `dead` must not
/// call it dead outright: it may be compiled only for another target, feature or
/// platform, and pith sees one source tree, not one build.
///
/// Rust: a `#[cfg(…)]` / `#[cfg_attr(…)]` on the item or on any enclosing `mod`/`impl`
/// (`cfg(test)` excluded — tests are roots already). C/C++: an enclosing `#if` /
/// `#ifdef` / `#ifndef` / `#else`, include guards excluded. Go: a `//go:build` line.
fn build_guard(fn_node: Node, src: &str, lines: &[&str], lang: Lang) -> Option<String> {
    let bytes = src.as_bytes();
    let short = |s: &str| {
        let s = s.lines().next().unwrap_or("").trim();
        if s.chars().count() > 60 { format!("{}…", s.chars().take(59).collect::<String>()) } else { s.to_string() }
    };
    match lang {
        Lang::Rust => {
            let mut n = Some(fn_node);
            while let Some(cur) = n {
                if matches!(cur.kind(), "function_item" | "mod_item" | "impl_item" | "trait_item") {
                    let mut prev = cur.prev_sibling();
                    while let Some(p) = prev.filter(|p| matches!(p.kind(), "attribute_item" | "line_comment" | "block_comment")) {
                        let t = text(p, bytes);
                        if (t.starts_with("#[cfg(") || t.starts_with("#[cfg_attr(")) && !t.starts_with("#[cfg(test)]") {
                            return Some(short(t));
                        }
                        prev = p.prev_sibling();
                    }
                }
                n = cur.parent();
            }
            None
        }
        Lang::C | Lang::Cpp => {
            let mut n = fn_node.parent();
            while let Some(cur) = n {
                if matches!(cur.kind(), "preproc_if" | "preproc_ifdef" | "preproc_elif" | "preproc_else" | "preproc_elifdef") {
                    let head = short(text(cur, bytes));
                    let top = cur.parent().map(|p| p.kind() == "translation_unit").unwrap_or(false);
                    // `#ifndef FOO_H` wrapping the whole file is an include guard, not a
                    // build condition: everything in the header is always compiled.
                    let include_guard = top && head.starts_with("#ifndef") && src[cur.end_byte()..].trim().is_empty();
                    if !include_guard {
                        return Some(if cur.kind() == "preproc_else" {
                            cur.parent().map(|p| format!("{} (#else)", short(text(p, bytes)))).unwrap_or(head)
                        } else {
                            head
                        });
                    }
                }
                n = cur.parent();
            }
            None
        }
        Lang::Go => lines.iter().take(20).map(|l| l.trim()).find(|l| l.starts_with("//go:build") || l.starts_with("// +build")).map(short),
        _ => None,
    }
}

fn is_test_context(label: &str, fname: &str) -> bool {
    label.contains("/test") || label.contains("test/") || label.contains("_test.") || label.contains(".test.") || label.contains(".spec.")
        || fname.starts_with("test_") || fname.starts_with("Test")
}

/// Build the call graph from `(label, source, lang)` tuples. Files are parsed in
/// parallel (the expensive part); the cheap merge is sequential IN FILE ORDER, so the
/// result is deterministic (first-definition / first-call-site wins, same as before).
pub fn build_graph(files: &[(String, String, Lang)]) -> Graph {
    // Compile defs+calls only for the languages actually present.
    let mut present: Vec<Lang> = files.iter().map(|(_, _, l)| *l).collect();
    present.sort_by_key(|l| *l as u8);
    present.dedup();
    let mut defs_qs: HashMap<Lang, Query> = HashMap::new();
    let mut calls_qs: HashMap<Lang, Query> = HashMap::new();
    let mut refs_qs: HashMap<Lang, Query> = HashMap::new();
    for &lang in &present {
        if let Ok(q) = Query::new(&lang.ts_language(), lang.defs_q()) {
            defs_qs.insert(lang, q);
        }
        if let Ok(q) = Query::new(&lang.ts_language(), lang.calls_q()) {
            calls_qs.insert(lang, q);
        }
        if let Ok(q) = Query::new(&lang.ts_language(), lang.refs_q()) {
            refs_qs.insert(lang, q);
        }
    }

    // Per file → its cache Entry (defs + edges), parsed concurrently — OR reused from
    // the content-hash cache when the file is unchanged (the ultra-fast repeat path).
    let cached = crate::cache::load();
    let partials: Vec<(String, u64, crate::cache::Entry)> = files
        .par_iter()
        .map(|(label, src, lang)| {
            let h = crate::cache::content_hash(src);
            let entry = match cached.get(&h) {
                Some(e) => e.clone(),
                None => extract_file(src, *lang, defs_qs.get(lang), calls_qs.get(lang), refs_qs.get(lang)),
            };
            (label.clone(), h, entry)
        })
        .collect();

    // Rebuild + persist the cache from exactly this run's files (prunes stale entries).
    // Only write when the content-hash set actually changed vs what we loaded — on a pure
    // repeat query (all cache hits, same files) the on-disk cache is already correct, so
    // we skip serialising + rewriting every entry. Saves the dominant cost of a warm run.
    let mut fresh = HashMap::new();
    for (_, h, e) in &partials {
        fresh.entry(*h).or_insert_with(|| e.clone());
    }
    let changed = fresh.len() != cached.len() || fresh.keys().any(|k| !cached.contains_key(k));
    if changed {
        crate::cache::save(&fresh);
    }

    // Pass 1 — every definition site, so a call can be resolved to the RIGHT one.
    //
    // Keying nodes by bare name is what used to make `run` in six crates one node, and
    // with it `impact` reported 276 functions reaching a symbol three of them could see.
    // A name defined once still keys itself (no cost, no change); only a homonym is
    // qualified by its defining file.
    let mut sites: HashMap<String, Vec<(String, usize, String)>> = HashMap::new();
    for (label, _h, e) in &partials {
        for (name, line, container) in &e.defs {
            let v = sites.entry(name.clone()).or_default();
            if !v.iter().any(|(p, _, _)| p == label) {
                v.push((label.clone(), *line, container.clone()));
            }
        }
    }
    let mut by_name: HashMap<String, Vec<String>> = HashMap::new();
    let mut key_site: HashMap<String, (String, usize)> = HashMap::new();
    let mut key_container: HashMap<String, String> = HashMap::new();
    for (name, mut v) in sites {
        v.sort();
        if v.len() == 1 {
            let (p, l, c) = v.pop().unwrap();
            key_site.insert(name.clone(), (p, l));
            key_container.insert(name.clone(), c);
            by_name.insert(name.clone(), vec![name]);
        } else {
            let keys: Vec<String> = v.iter().map(|(p, _, _)| qualify(&name, p)).collect();
            for (k, (p, l, c)) in keys.iter().zip(v.into_iter()) {
                key_site.insert(k.clone(), (p, l));
                key_container.insert(k.clone(), c);
            }
            by_name.insert(name, keys);
        }
    }

    // The key(s) `name` resolves to when it is CALLED from `from`. In order, each step
    // only narrowing: what the call site says (`pith::cli::run`, `Graph::new`, the
    // import that brought the name in) · the file's weak hints (`#include "graph.h"`) ·
    // same language family · nearest definition by shared path prefix. Genuine ties keep
    // every candidate — pith would rather report two possible callees than invent one.
    let pick = |name: &str, from: &str, hints: &[String], weak: &[String]| -> (Vec<String>, bool) {
        let keys = match by_name.get(name) {
            Some(k) => k,
            // Not defined in this project (a libc / stdlib / framework call): keep the
            // bare name, exactly as before, so external edges are still visible.
            None => return (vec![name.to_string()], false),
        };
        if keys.len() == 1 {
            return (keys.clone(), false);
        }
        let site = |k: &String| key_site.get(k).map(|(p, _)| p.as_str()).unwrap_or("");
        let mut cands: Vec<&String> = keys.iter().collect();
        let mut hinted = false;
        for tier in [hints, weak] {
            let s = |k: &String| crate::resolve::score(tier, site(k), key_container.get(k).map(|c| c.as_str()).unwrap_or(""));
            let best = cands.iter().map(|k| s(k)).max().unwrap_or(0);
            if best > 0 {
                cands.retain(|k| s(k) == best);
                hinted = true;
                break;
            }
        }
        // Production code cannot call into a test file (`tests/cli.rs` is its own crate,
        // a `_test.go` is not linked into the binary), so a test-file namesake is only a
        // candidate for a caller that is itself a test.
        if !is_test_context(from, "") && cands.iter().any(|k| !is_test_context(site(k), "")) {
            cands.retain(|k| !is_test_context(site(k), ""));
        }
        let settled = hinted && cands.len() == 1;
        let fam = crate::resolve::family(from);
        if cands.iter().any(|k| crate::resolve::family(site(k)) == fam) {
            cands.retain(|k| crate::resolve::family(site(k)) == fam);
        }
        let best = cands.iter().map(|k| proximity(site(k), from)).max().unwrap_or(0);
        (cands.into_iter().filter(|k| proximity(site(k), from) == best).cloned().collect(), settled)
    };
    // A definition's own key is exact: it is the one defined in THIS file.
    let own = |name: &str, label: &str| -> String {
        match by_name.get(name) {
            Some(keys) if keys.len() > 1 => qualify(name, label),
            _ => name.to_string(),
        }
    };

    // Pass 2 — deterministic sequential merge (files order preserved by collect()).
    // is_test is applied here from the LABEL (path), not cached.
    let mut g = Graph::default();
    let mut all_value_ids: HashSet<String> = HashSet::new();
    let mut all_exported: HashSet<String> = HashSet::new();
    for (label, _h, e) in &partials {
        for (name, line, _) in &e.defs {
            let k = own(name, label);
            g.defs.entry(k.clone()).or_insert((label.clone(), *line));
            if let Some((_, guard)) = e.guards.iter().find(|(l, _)| l == line) {
                g.guards.insert((label.clone(), *line), guard.clone());
            }
            // Two ways to be a test: the path says so, or the definition carries a test
            // annotation. A Rust `mod tests` lives inside an ordinary `src/` file, so
            // without the second one its tests read as unreachable production code.
            if is_test_context(label, name) || e.tests.contains(name) {
                g.tests.insert(k);
            }
        }
        for (caller, callee, line, hints) in &e.edges {
            let ck = own(caller, label);
            let (targets, settled) = pick(callee, label, hints, &e.weak);
            for tk in targets {
                if settled {
                    g.hinted.insert((ck.clone(), tk.clone()));
                }
                g.edges.entry(ck.clone()).or_default().entry(tk.clone()).or_insert((label.clone(), *line));
                g.redges.entry(tk).or_default().insert(ck.clone());
            }
        }
        all_value_ids.extend(e.value_ids.iter().cloned());
        all_exported.extend(e.exported.iter().cloned());
    }
    // A value-used identifier that names a defined function is a callback root; an
    // exported one is a public-API root. Both arrive as bare names (they are extracted
    // per file, before keys exist), so every definition of that name is a root — the
    // conservative direction: a root too many hides no dead code, a root too few
    // invents some.
    let roots_of = |ids: HashSet<String>| -> HashSet<String> {
        ids.into_iter().filter_map(|id| by_name.get(&id).cloned()).flatten().collect()
    };
    g.value_referenced = roots_of(all_value_ids);
    g.exported = roots_of(all_exported);
    g.by_name = by_name;
    g
}

/// Bump this whenever `extract_file` changes what it extracts.
///
/// The cache is keyed by file CONTENT, so identical bytes always hit — including bytes
/// whose cached entry was produced by an older, less complete extractor. Nothing else
/// invalidates it, so this number is the invalidation. It lives here, next to the
/// function it describes, because that is the only place anyone will remember to look.
///
/// 5: five more languages parse · 6: test-annotated definitions stored
/// 7: calls inside Rust macro token trees · 8: …and the parenthesised group is matched
///    correctly, so those calls are actually found
/// 9: definition containers + per-call resolution hints (qualifier, imports) stored
/// 10: build conditions (`#[cfg]`, `#if`, `//go:build`) of each definition stored
pub const EXTRACTOR_VERSION: u32 = 10;

/// Parse one file and extract its (defs, edges) — the cacheable, path-independent unit.
/// Calls are attributed to their enclosing function by byte-range containment (O(calls
/// × funcs), no parent-walk), so one huge file can't dominate.
fn extract_file(src: &str, lang: Lang, defs_q: Option<&Query>, calls_q: Option<&Query>, refs_q: Option<&Query>) -> crate::cache::Entry {
    let bytes = src.as_bytes();
    let lines: Vec<&str> = src.lines().collect();
    let mut e = crate::cache::Entry::default();
    let mut value_ids: HashSet<String> = HashSet::new();
    let tree = match parse_with(lang, src) {
        Some(t) => t,
        None => return e,
    };
    let root = tree.root_node();
    let imports = crate::resolve::imports(root, bytes, lang);
    let mut funcs: Vec<(usize, usize, String)> = Vec::new();
    if let Some(dq) = defs_q {
        run_q(dq, root, bytes, |m, query| {
            let fn_node = match m.captures.iter().find(|c| query.capture_names()[c.index as usize] == "fn").map(|c| c.node) {
                Some(n) => n,
                None => return,
            };
            if let Some(decl) = cap(m, query, "decl") {
                if let Some((_, name)) = base_ident(decl, bytes, lang) {
                    if is_exported(fn_node, lang, &name) {
                        e.exported.push(name.clone());
                    }
                    let row = decl.start_position().row + 1;
                    if has_test_attr(&lines, fn_node.start_position().row + 1) {
                        e.tests.push(name.clone());
                    }
                    if let Some(g) = build_guard(fn_node, src, &lines, lang) {
                        e.guards.push((row, g));
                    }
                    e.defs.push((name.clone(), row, crate::resolve::container(fn_node, decl, bytes, lang)));
                    funcs.push((fn_node.start_byte(), fn_node.end_byte(), name));
                }
            }
        });
    }
    if let Some(cq) = calls_q {
        run_q(cq, root, bytes, |m, query| {
            let fnode = match cap(m, query, "fn") {
                Some(n) => n,
                None => return,
            };
            let name_node = if lang.is_leaf(fnode.kind()) {
                fnode
            } else if let Some(f) = lang.member_field(fnode) {
                f
            } else {
                return;
            };
            let callee = text(name_node, bytes).to_string();
            let call = cap(m, query, "call").unwrap_or(fnode);
            let co = call.start_byte();
            // Everything the call site writes before the name — `pith::cli::`, `self.`,
            // `new ` — is what says WHICH definition of a homonym it means.
            let prefix = src.get(co..name_node.start_byte().max(co)).unwrap_or("");
            let hints = crate::resolve::call_hints(prefix, &callee, &imports);
            if let Some((_, _, caller)) = funcs.iter().filter(|(s, e, _)| *s <= co && co < *e).max_by_key(|(s, _, _)| *s) {
                e.edges.push((caller.clone(), callee, call.start_position().row + 1, hints));
            }
        });
    }
    // Rust macro bodies are TOKEN TREES, not expressions: the grammar does not parse
    // inside them, so every call in an `assert_eq!`, `write!` or `matches!` was invisible
    // to the graph. In Rust that is most of the test suite — which is why functions
    // exercised only through `assert_eq!(splice_file(…), …)` read as untested, and then
    // as dead. Scanning the tokens for `ident (` recovers those edges deterministically.
    if lang == Lang::Rust {
        for (callee, row, byte) in macro_calls(root, bytes) {
            if let Some((_, _, caller)) = funcs.iter().filter(|(s, e, _)| *s <= byte && byte < *e).max_by_key(|(s, _, _)| *s) {
                let hints = crate::resolve::call_hints("", &callee, &imports);
                e.edges.push((caller.clone(), callee, row, hints));
            }
        }
    }

    // Value-use identifiers: every leaf identifier that is NOT the callee of a call and
    // NOT a definition name. Those that name a function (resolved at merge) are callback
    // roots. Over-collecting plain variable reads is harmless — the merge keeps only the
    // ones that match a function def (a conservative, keeps-alive filter).
    if let Some(rq) = refs_q {
        run_q(rq, root, bytes, |m, query| {
            // A string literal's content (PHP `@str`): a dynamic-call / callback name
            // candidate — `schedule("on_tick")`, `usort($a, "cmp")`, `$fn = "f"; $fn()`.
            // Kept only if it names a defined function at merge, so this can't invent edges.
            if let Some(s) = cap(m, query, "str") {
                value_ids.insert(text(s, bytes).to_string());
                return;
            }
            let n = match cap(m, query, "id") {
                Some(n) => n,
                None => return,
            };
            if !lang.is_leaf(n.kind()) || lang.is_callee(n) || is_definition_name(n, lang) {
                return;
            }
            value_ids.insert(text(n, bytes).to_string());
        });
    }
    e.value_ids = value_ids.into_iter().collect();
    let mut weak: Vec<String> = imports.weak.iter().map(|t| crate::resolve::norm(t)).filter(|t| !t.is_empty()).collect();
    weak.dedup();
    e.weak = weak;
    e
}

/// Calls hiding inside Rust macro token trees, as (callee, line, byte offset).
///
/// A `token_tree` is an unparsed run of tokens, so the only structure available is
/// adjacency: an `identifier` immediately followed by `(` is a call, and nothing else in
/// a token tree looks like that. Nested token trees are walked too, so a macro inside a
/// macro is not a blind spot either.
fn macro_calls(root: Node, src: &[u8]) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if n.kind() == "token_tree" {
            let mut i = 0;
            while i + 1 < n.child_count() {
                let (a, b) = (n.child(i), n.child(i + 1));
                if let (Some(a), Some(b)) = (a, b) {
                    // `ident` immediately followed by a parenthesised token group. The
                    // group is itself a `token_tree` — the delimiters are not loose
                    // tokens — so the shape to look for is adjacency, not a bare `(`.
                    let parens = b.kind() == "token_tree" && b.child(0).map(|c| c.kind() == "(").unwrap_or(false);
                    if a.kind() == "identifier" && parens && a.end_byte() == b.start_byte() {
                        out.push((text(a, src).to_string(), a.start_position().row + 1, a.start_byte()));
                    }
                }
                i += 1;
            }
        }
        let mut c = n.walk();
        for child in n.children(&mut c) {
            stack.push(child);
        }
    }
    out
}

/// Is this definition public API in an explicit-visibility language? Rust: the
/// `function_item` (free fn OR `impl` method) carries a `visibility_modifier` child
/// (`pub`, `pub(crate)`, …). JS/TS: the definition sits under an `export_statement`
/// somewhere up the tree — covers `export function`, `export const f = …`, and methods of
/// an `export class`. C/C++/PHP always return false: external linkage is their default,
/// not a deliberate API marker, so `dead` stays useful for finding unused non-static
/// functions in an application.
fn is_exported(fn_node: Node, lang: Lang, name: &str) -> bool {
    match lang {
        Lang::Rust => fn_node.children(&mut fn_node.walk()).any(|c| c.kind() == "visibility_modifier"),
        // JS/TS: an `export` on this declaration — reached through the declaration
        // wrappers only. Walking the whole ancestor chain made every arrow function
        // nested inside an exported component "exported" too, which is not what any
        // reader of that word means.
        Lang::Js | Lang::Ts | Lang::Tsx => {
            let mut n = fn_node.parent();
            while let Some(cur) = n {
                match cur.kind() {
                    "export_statement" => return true,
                    // Declaration wrappers, and the body of a class or interface: a
                    // method of an exported class IS public API. A function body is not
                    // on this list, which is the whole point — what is nested inside an
                    // exported function is private to it.
                    "lexical_declaration" | "variable_declaration" | "variable_declarator"
                    | "declaration" | "ambient_declaration" | "class_declaration" | "class"
                    | "class_body" | "abstract_class_declaration" | "interface_declaration"
                    | "interface_body" | "object_type" | "internal_module" | "module" => n = cur.parent(),
                    _ => return false,
                }
            }
            false
        }
        Lang::C | Lang::Cpp | Lang::Php => false,
        // Go says it in the name: an identifier starting with an upper-case letter is
        // exported from its package, and nothing else is. It is the one language where
        // this is a rule the compiler enforces, not a convention.
        Lang::Go => name.chars().next().map(|c| c.is_uppercase()).unwrap_or(false),
        // Python has no visibility keyword; the leading underscore is the whole
        // convention. Treating every public def as an API root keeps `dead` honest in a
        // language where the call graph cannot see reflection, decorators or duck-typed
        // dispatch — it reports only what is BOTH unreferenced and marked private.
        Lang::Py => !name.starts_with('_'),
        // Ruby is the same story with even more dynamism (send, method_missing,
        // metaprogrammed accessors), so nothing is claimed dead on graph evidence alone.
        Lang::Ruby => !name.starts_with('_'),
        // Java / C# state visibility in a modifier list on the declaration itself.
        Lang::Java | Lang::Cs => has_public_modifier(fn_node),
        // Kotlin is the mirror image: public is the DEFAULT, so the surface is everything
        // an explicit private/internal/protected does not take off it.
        Lang::Kt => !has_kotlin_restriction(fn_node),
    }
}

/// Does this declaration carry a `public` (or, in C#, `protected`/`internal`) modifier?
/// Both grammars hang the keywords off a `modifiers`/`modifier` child of the
/// declaration, so one text scan of those children answers it.
fn has_public_modifier(node: Node) -> bool {
    let mut c = node.walk();
    for child in node.children(&mut c) {
        if !matches!(child.kind(), "modifiers" | "modifier") {
            continue;
        }
        let mut c2 = child.walk();
        for kw in child.children(&mut c2) {
            if matches!(kw.kind(), "public" | "protected" | "internal") {
                return true;
            }
        }
    }
    false
}

/// Kotlin's default visibility is public, so the question is the inverse of Java's: a
/// declaration leaves the public surface only when it carries an explicit `private`,
/// `internal` or `protected` in its modifier list. `public` is legal but redundant, and
/// its absence means nothing.
fn has_kotlin_restriction(node: Node) -> bool {
    let mut c = node.walk();
    for child in node.children(&mut c) {
        if child.kind() != "modifiers" {
            continue;
        }
        let mut c2 = child.walk();
        for m in child.children(&mut c2) {
            if m.kind() != "visibility_modifier" {
                continue;
            }
            let mut c3 = m.walk();
            for kw in m.children(&mut c3) {
                if matches!(kw.kind(), "private" | "internal" | "protected") {
                    return true;
                }
            }
        }
    }
    false
}

impl Graph {
    /// Every node key `name` can mean. A name defined once resolves to itself; a homonym
    /// resolves to one key per defining file; anything else (a node key already, or an
    /// external symbol this project never defines) passes through untouched.
    ///
    /// Every per-symbol accessor goes through this, which is why they all still take the
    /// plain name a caller typed while the graph underneath is per-definition.
    pub fn keys_for<'a>(&'a self, name: &'a str) -> Vec<&'a str> {
        match self.by_name.get(name) {
            Some(keys) => keys.iter().map(|k| k.as_str()).collect(),
            None => vec![name],
        }
    }

    /// Where each definition of `name` lives, when there is more than one. Empty for an
    /// unambiguous name — so a caller can say "`run` is 6 different functions, say which"
    /// instead of silently answering about all six at once.
    pub fn homonyms(&self, name: &str) -> Vec<(&str, usize)> {
        let keys = match self.by_name.get(name) {
            Some(k) if k.len() > 1 => k,
            _ => return Vec::new(),
        };
        let mut v: Vec<(&str, usize)> =
            keys.iter().filter_map(|k| self.defs.get(k)).map(|(p, l)| (p.as_str(), *l)).collect();
        v.sort_unstable();
        v
    }

    pub fn path(&self, a: &str, b: &str) -> Option<CallChain> {
        let targets: HashSet<&str> = self.keys_for(b).into_iter().collect();
        for start in self.keys_for(a) {
            if targets.contains(start) {
                return Some(vec![(name_of(start).to_string(), None)]);
            }
            let mut prev: HashMap<&str, &str> = HashMap::new();
            let mut q = VecDeque::new();
            q.push_back(start);
            prev.insert(start, start);
            while let Some(cur) = q.pop_front() {
                if let Some(callees) = self.edges.get(cur) {
                    for next in callees.keys() {
                        if !prev.contains_key(next.as_str()) {
                            prev.insert(next, cur);
                            if targets.contains(next.as_str()) {
                                return Some(self.reconstruct(start, next.as_str(), &prev));
                            }
                            q.push_back(next);
                        }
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
            let site = if i == 0 { None } else { self.edges.get(names[i - 1]).and_then(|m| m.get(*name)).cloned() };
            out.push((name_of(name).to_string(), site));
        }
        out
    }

    pub fn impact(&self, f: &str) -> (Vec<(String, usize)>, bool) {
        let mut seen: HashMap<&str, usize> = HashMap::new();
        let mut q = VecDeque::new();
        for k in self.keys_for(f) {
            seen.insert(k, 0);
            q.push_back(k);
        }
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
        // The reachers come back as node KEYS, not display names: two functions called
        // `run` are two answers, and the caller needs to be able to ask `def_site` /
        // `is_test` about the right one. Print them through `name_of`.
        let mut out: Vec<(String, usize)> =
            seen.into_iter().filter(|(_, d)| *d > 0).map(|(k, d)| (k.to_string(), d)).collect();
        out.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        (out, covered)
    }

    pub fn def_site(&self, name: &str) -> Option<&(String, usize)> {
        self.defs.get(name).or_else(|| self.keys_for(name).first().and_then(|k| self.defs.get(*k)))
    }

    /// The reachability roots: `main`, every callback-wired function (used as a value),
    /// every exported public-API symbol (`pub`/`export`), every test function, plus any
    /// caller-supplied extras. Test functions are roots so test-only helpers aren't
    /// reported dead; exported symbols are roots so a library's public surface isn't.
    fn roots(&self, extra: &[String]) -> HashSet<String> {
        let mut r: HashSet<String> = self.value_referenced.clone();
        // "main" and any caller-supplied root are bare names; every definition of them is
        // a root (a workspace has one `main` per binary, and each is an entry point).
        for k in self.keys_for("main") {
            r.insert(k.to_string());
        }
        for e in &self.exported {
            r.insert(e.clone());
        }
        for t in &self.tests {
            r.insert(t.clone());
        }
        for e in extra {
            for k in self.keys_for(e) {
                r.insert(k.to_string());
            }
        }
        r
    }

    /// Forward reachability: every function reachable by direct calls from any root.
    fn reach(&self, roots: &HashSet<String>) -> HashSet<String> {
        let mut seen: HashSet<String> = roots.clone();
        let mut q: VecDeque<String> = roots.iter().cloned().collect();
        while let Some(cur) = q.pop_front() {
            if let Some(callees) = self.edges.get(&cur) {
                for next in callees.keys() {
                    if seen.insert(next.clone()) {
                        q.push_back(next.clone());
                    }
                }
            }
        }
        seen
    }

    /// Source-level DEAD functions: defined but not reachable from any root. This is the
    /// transitive, entry-point-aware answer `callers` alone cannot give (a function with
    /// callers can still be dead if all its callers are). NOT linker/`#ifdef`-aware — a
    /// candidate list, not a proof; pair with `--gc-sections` at the linker.
    pub fn dead(&self, extra_roots: &[String]) -> (Vec<(String, String, usize)>, usize) {
        let roots = self.roots(extra_roots);
        let reachable = self.reach(&roots);
        let mut dead: Vec<(String, String, usize)> = self
            .defs
            .iter()
            .filter(|(name, _)| !reachable.contains(name.as_str()))
            .map(|(name, (p, l))| (name_of(name).to_string(), p.clone(), *l))
            .collect();
        dead.sort();
        (dead, reachable.len())
    }

    /// Is `name` reachable from an entry point (main / a callback / a test / extra root)?
    pub fn is_reachable(&self, name: &str, extra_roots: &[String]) -> bool {
        let reached = self.reach(&self.roots(extra_roots));
        self.keys_for(name).into_iter().any(|k| reached.contains(k))
    }

    pub fn is_root(&self, name: &str) -> bool {
        self.keys_for(name).into_iter().any(|k| {
            name_of(k) == "main"
                || self.value_referenced.contains(k)
                || self.exported.contains(k)
                || self.tests.contains(k)
        })
    }

    /// Functions `name` calls, as (callee, path, call-site line).
    pub fn callees(&self, name: &str) -> Vec<(String, String, usize)> {
        let mut v: Vec<(String, String, usize)> = self
            .keys_for(name)
            .into_iter()
            .filter_map(|k| self.edges.get(k))
            .flat_map(|m| m.iter().map(|(k, (p, l))| (name_of(k).to_string(), p.clone(), *l)))
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// Like `callees`, but each callee is the node KEY rather than its display name, so
    /// the caller can ask `def_site` about the definition that was actually resolved —
    /// which of two `parse`s this call reaches, not merely that it calls "a parse".
    pub fn callees_keyed(&self, name: &str) -> Vec<(String, String, usize)> {
        let mut v: Vec<(String, String, usize)> = self
            .keys_for(name)
            .into_iter()
            .filter_map(|k| self.edges.get(k))
            .flat_map(|m| m.iter().map(|(k, (p, l))| (k.clone(), p.clone(), *l)))
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// Functions that call `name` directly, as (caller, path, call-site line).
    pub fn callers(&self, name: &str) -> Vec<(String, String, usize)> {
        let mut v: Vec<(String, String, usize)> = Vec::new();
        for key in self.keys_for(name) {
            let set = match self.redges.get(key) {
                Some(s) => s,
                None => continue,
            };
            for c in set {
                if let Some((p, l)) = self.edges.get(c).and_then(|m| m.get(key)) {
                    v.push((name_of(c).to_string(), p.clone(), *l));
                }
            }
        }
        v.sort();
        v.dedup();
        v
    }

    // ── repo-level accessors (the graph as a whole, not one symbol) ─────────
    //
    // The per-symbol verbs above answer "what about X". These expose the same graph
    // in aggregate, so a caller outside this crate can rank and group it without
    // re-parsing. All are pure reads and all return deterministic (sorted) order.

    /// Every DEFINED entry point, sorted: `main`, anything used as a value (callback),
    /// the exported surface, and tests. The same set the private `roots` seeds
    /// reachability from, narrowed to symbols this project actually defines.
    pub fn entry_points(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self
            .defs
            .keys()
            .filter(|k| self.is_root(k))
            .map(|k| name_of(k))
            .collect();
        v.sort_unstable();
        v
    }

    /// The public API surface: definitions an explicit-visibility language marks
    /// exported (`pub fn`, `export …`). Empty for C/C++/PHP — see `exported`'s note.
    pub fn exported_names(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.exported.iter().map(|s| name_of(s)).collect();
        v.sort_unstable();
        v
    }

    /// Is this definition a test function (or defined in a test file)?
    pub fn is_test(&self, name: &str) -> bool {
        self.keys_for(name).into_iter().any(|k| self.tests.contains(k))
    }

    /// Is this definition referenced as a VALUE somewhere (callback / fn-pointer)?
    pub fn is_value_referenced(&self, name: &str) -> bool {
        self.keys_for(name).into_iter().any(|k| self.value_referenced.contains(k))
    }

    /// How many distinct functions call `name` directly.
    pub fn caller_count(&self, name: &str) -> usize {
        let mut seen: HashSet<&str> = HashSet::new();
        for key in self.keys_for(name) {
            if let Some(set) = self.redges.get(key) {
                seen.extend(set.iter().map(|c| name_of(c)));
            }
        }
        seen.len()
    }

    /// Every direct call edge in the project as (caller, callee, path, line), sorted.
    /// The raw material for aggregating the graph by module/directory.
    pub fn edges_all(&self) -> Vec<(&str, &str, &str, usize)> {
        let mut v: Vec<(&str, &str, &str, usize)> = self
            .edges
            .iter()
            .flat_map(|(from, m)| m.iter().map(move |(to, (p, l))| (name_of(from), name_of(to), p.as_str(), *l)))
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Every edge by node KEY — (caller, callee, call-site path, line, settled) — where
    /// `settled` means the callee is a homonym its call site named exactly one of.
    /// `name_of` turns a key back into the plain name, `def_of_key` into its definition.
    pub fn edges_keyed(&self) -> Vec<(&str, &str, &str, usize, bool)> {
        let mut v: Vec<(&str, &str, &str, usize, bool)> = self
            .edges
            .iter()
            .flat_map(|(from, m)| {
                m.iter().map(move |(to, (p, l))| (from.as_str(), to.as_str(), p.as_str(), *l, self.hinted.contains(&(from.clone(), to.clone()))))
            })
            .collect();
        v.sort_unstable();
        v
    }

    /// Where the node `key` is defined.
    pub fn def_of_key(&self, key: &str) -> Option<&(String, usize)> {
        self.defs.get(key)
    }

    /// The build condition the definition at `path:line` sits behind, if any —
    /// `#[cfg(unix)]`, `#ifdef HAVE_X`, `//go:build linux`. Flagged, never evaluated.
    pub fn guard(&self, path: &str, line: usize) -> Option<&str> {
        self.guards.get(&(path.to_string(), line)).map(|s| s.as_str())
    }
}

// ── identifier location (rename) ────────────────────────────────────────────

/// One identifier occurrence, with the byte range needed to rewrite it in place.
pub struct IdentLoc {
    pub path: String,
    pub start_byte: usize,
    pub end_byte: usize,
    pub line: usize,
}

/// Every AST identifier node whose text is exactly `name`, across the given files.
///
/// This is what makes `edit`'s rename safe where `sed` is not: the spans come from
/// the parse tree, so a matching word inside a string literal, a comment or a longer
/// identifier is never touched. Resolution is still by NAME (pith's documented
/// limit) — homonyms in unrelated scopes merge, so scope with `--path` on a common
/// name.
pub fn locate_idents(files: &[(String, String, Lang)], name: &str) -> Vec<IdentLoc> {
    let mut refs_qs: HashMap<Lang, Query> = HashMap::new();
    for &lang in &Lang::ALL {
        if let Ok(q) = Query::new(&lang.ts_language(), lang.refs_q()) {
            refs_qs.insert(lang, q);
        }
    }
    let mut out: Vec<IdentLoc> = files
        .par_iter()
        .flat_map_iter(|(label, src, lang)| {
            let mut local: Vec<IdentLoc> = Vec::new();
            if !src.contains(name) {
                return local.into_iter();
            }
            let bytes = src.as_bytes();
            let rq = match refs_qs.get(lang) {
                Some(q) => q,
                None => return local.into_iter(),
            };
            let tree = match parse_with(*lang, src) {
                Some(t) => t,
                None => return local.into_iter(),
            };
            run_q(rq, tree.root_node(), bytes, |m, query| {
                if let Some(n) = cap(m, query, "id") {
                    if text(n, bytes) == name {
                        local.push(IdentLoc {
                            path: label.clone(),
                            start_byte: n.start_byte(),
                            end_byte: n.end_byte(),
                            line: n.start_position().row + 1,
                        });
                    }
                }
            });
            local.into_iter()
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.start_byte.cmp(&b.start_byte)));
    // A node can be captured by more than one pattern in refs_q; keep one span each.
    out.dedup_by(|a, b| a.path == b.path && a.start_byte == b.start_byte);
    out
}

/// Locate every definition AND every identifier occurrence an `edit` plan needs, in
/// **one** parse of the tree.
///
/// The naive shape — call `locate_symbol` per op — re-parses the whole repo once per
/// step, so a ten-step plan pays ten full passes. A plan is known up front, so the
/// names are too: parse each file once, run the defs query and the refs query over
/// that single tree, and bucket the results by name. Plan cost stops scaling with the
/// number of edits.
#[allow(clippy::type_complexity)]
pub fn locate_for_edit(
    files: &[(String, String, Lang)],
    def_names: &[String],
    ident_names: &[String],
) -> (HashMap<String, Vec<DefLoc>>, HashMap<String, Vec<IdentLoc>>) {
    let mut defs_qs: HashMap<Lang, Query> = HashMap::new();
    let mut refs_qs: HashMap<Lang, Query> = HashMap::new();
    for &lang in &Lang::ALL {
        if let Ok(q) = Query::new(&lang.ts_language(), lang.defs_q()) {
            defs_qs.insert(lang, q);
        }
        if !ident_names.is_empty() {
            if let Ok(q) = Query::new(&lang.ts_language(), lang.refs_q()) {
                refs_qs.insert(lang, q);
            }
        }
    }
    // A file that mentions none of the names cannot define or reference one — skip
    // the parse entirely, the same pre-gate the single-name locators use.
    let gates: Vec<&str> = def_names.iter().chain(ident_names).map(|n| leaf_token(n)).filter(|g| !g.is_empty()).collect();

    let found: Vec<(Vec<(String, DefLoc)>, Vec<(String, IdentLoc)>)> = files
        .par_iter()
        .map(|(label, src, lang)| {
            let mut ds: Vec<(String, DefLoc)> = Vec::new();
            let mut is: Vec<(String, IdentLoc)> = Vec::new();
            if !gates.iter().any(|g| src.contains(g)) {
                return (ds, is);
            }
            let bytes = src.as_bytes();
            let tree = match parse_with(*lang, src) {
                Some(t) => t,
                None => return (ds, is),
            };
            let root = tree.root_node();
            if let Some(dq) = defs_qs.get(lang) {
                run_q(dq, root, bytes, |m, query| {
                    let decl = match cap(m, query, "decl") {
                        Some(n) => n,
                        None => return,
                    };
                    let got = match base_ident(decl, bytes, *lang) {
                        Some((_, s)) => s,
                        None => return,
                    };
                    if !def_names.iter().any(|n| n == &got) {
                        return;
                    }
                    let hit_cap = m.captures.iter().find(|c| query.capture_names()[c.index as usize] != "decl");
                    let outer = hit_cap.map(|c| c.node).unwrap_or(decl);
                    let is_proto = hit_cap.map(|c| query.capture_names()[c.index as usize] == "proto").unwrap_or(false);
                    let body = body_of(outer).map(|b| (b.start_byte(), b.end_byte()));
                    ds.push((
                        got,
                        DefLoc {
                            path: label.clone(),
                            start_byte: outer.start_byte(),
                            end_byte: outer.end_byte(),
                            body,
                            start_line: outer.start_position().row + 1,
                            end_line: outer.end_position().row + 1,
                            is_proto,
                        },
                    ));
                });
            }
            if let Some(rq) = refs_qs.get(lang) {
                run_q(rq, root, bytes, |m, query| {
                    if let Some(n) = cap(m, query, "id") {
                        let got = text(n, bytes);
                        if ident_names.iter().any(|x| x == got) {
                            is.push((
                                got.to_string(),
                                IdentLoc {
                                    path: label.clone(),
                                    start_byte: n.start_byte(),
                                    end_byte: n.end_byte(),
                                    line: n.start_position().row + 1,
                                },
                            ));
                        }
                    }
                });
            }
            (ds, is)
        })
        .collect();

    let mut defs: HashMap<String, Vec<DefLoc>> = HashMap::new();
    let mut idents: HashMap<String, Vec<IdentLoc>> = HashMap::new();
    for (ds, is) in found {
        for (name, d) in ds {
            defs.entry(name).or_default().push(d);
        }
        for (name, i) in is {
            idents.entry(name).or_default().push(i);
        }
    }
    for v in defs.values_mut() {
        v.sort_by(|a, b| a.is_proto.cmp(&b.is_proto).then_with(|| a.path.cmp(&b.path)).then_with(|| a.start_line.cmp(&b.start_line)));
    }
    for v in idents.values_mut() {
        v.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.start_byte.cmp(&b.start_byte)));
        // refs_q can capture one node under several patterns; keep one span each.
        v.dedup_by(|a, b| a.path == b.path && a.start_byte == b.start_byte);
    }
    (defs, idents)
}

// ── single-file outline (`outline`, `at`) ────────────────────────────────────

/// One definition in a single file: what it is, the lines it spans, its signature.
/// The unit `outline` prints and `at` searches.
pub struct FileDef {
    pub name: String,
    pub kind: String,
    pub line: usize,
    pub end_line: usize,
    pub sig: String,
    pub doc: Option<String>,
    pub is_proto: bool,
    /// Public by its own language's rule (`pub`, `export`, an initial capital in Go).
    /// The signature slice does not always show it — TypeScript's `export` sits on a
    /// node above the function — and "is this part of the API" changes how it is edited.
    pub exported: bool,
}

/// Every definition in ONE source, in source order.
///
/// One parse of one file — no walk, no graph. That is the whole point: an agent that
/// has a path (from a compiler error, a traceback, a diff) should not pay a repo-wide
/// sweep to learn what is in that file, or which function owns line 812.
pub fn file_defs(src: &str, lang: Lang) -> Vec<FileDef> {
    let q = match Query::new(&lang.ts_language(), lang.defs_q()) {
        Ok(q) => q,
        Err(_) => return Vec::new(),
    };
    let tree = match parse_with(lang, src) {
        Some(t) => t,
        None => return Vec::new(),
    };
    let bytes = src.as_bytes();
    let mut out: Vec<FileDef> = Vec::new();
    let mut seen: HashSet<(String, usize)> = HashSet::new();
    run_q(&q, tree.root_node(), bytes, |m, query| {
        let decl = match cap(m, query, "decl") {
            Some(n) => n,
            None => return,
        };
        let name = match base_ident(decl, bytes, lang) {
            Some((_, s)) => s,
            None => return,
        };
        let hit_cap = m.captures.iter().find(|c| query.capture_names()[c.index as usize] != "decl");
        let outer = hit_cap.map(|c| c.node).unwrap_or(decl);
        let raw_kind = hit_cap.map(|c| query.capture_names()[c.index as usize]).unwrap_or("symbol");
        let line = outer.start_position().row + 1;
        if !seen.insert((name.clone(), line)) {
            return;
        }
        let name2 = name.clone();
        // A skeleton, not a dump: an arrow function has no separate body node, so its
        // "signature" is the whole expression and a 400-character line teaches nothing.
        let mut sig = signature_of(outer, bytes);
        if sig.chars().count() > 120 {
            sig = sig.chars().take(120).collect::<String>();
            sig.push('…');
        }
        out.push(FileDef {
            name,
            kind: raw_kind.to_string(),
            line,
            end_line: outer.end_position().row + 1,
            sig,
            doc: doc_block(outer, bytes).map(|d| {
                let c = d.replace('\n', " ").split_whitespace().collect::<Vec<_>>().join(" ");
                if c.len() > 120 { format!("{}…", &c[..120]) } else { c }
            }),
            is_proto: raw_kind == "proto",
            exported: is_exported(outer, lang, &name2),
        });
    });
    out.sort_by_key(|d| (d.line, d.end_line));
    out
}

/// How many ERROR / MISSING nodes the parser finds in `src`.
///
/// The gate `edit` needs: a body spliced in with an unbalanced brace produces a file
/// that still writes fine and only fails much later, at the compiler — or never, if no
/// `--check` was given. Counting rather than asking `has_error()` means a file that was
/// already unparseable (a template dialect, a macro the grammar cannot see) does not
/// block an edit; only an edit that makes things WORSE is refused.
pub fn parse_errors(src: &str, lang: Lang) -> usize {
    let masked;
    let src = if matches!(lang, Lang::C | Lang::Cpp) {
        masked = mask_c_attr_macros(src);
        &*masked
    } else {
        src
    };
    let tree = match parse_with(lang, src) {
        Some(t) => t,
        None => return 0,
    };
    let mut n = 0usize;
    let mut cur = tree.root_node().walk();
    let mut down = true;
    loop {
        if down {
            let node = cur.node();
            if node.is_error() || node.is_missing() {
                n += 1;
            }
        }
        if down && cur.goto_first_child() {
            continue;
        }
        if cur.goto_next_sibling() {
            down = true;
            continue;
        }
        if !cur.goto_parent() {
            return n;
        }
        down = false;
    }
}


/// GLib's attribute-like macros, as the C grammar sees them: an identifier where it
/// expects a type (`g_autofree char *p`, `G_GNUC_UNUSED static …`), a stray one at
/// file scope (`G_BEGIN_DECLS`), or one with arguments after a declarator
/// (`G_GNUC_PRINTF (1, 2)`). All valid C that parses as an ERROR, so the gate refused
/// correct edits to any GLib/GTK file. `g_auto(T)` / `g_autoptr(T)` parse fine.
const C_ATTR_MACROS: &[&str] = &["g_autofree", "G_BEGIN_DECLS", "G_END_DECLS"];
const C_ATTR_PREFIXES: &[&str] = &["G_GNUC_", "G_DEPRECATED", "GLIB_AVAILABLE_", "GLIB_DEPRECATED"];

/// Blank those macros (and a same-line argument list) to spaces in the text the gate
/// counts — byte offsets and newlines kept, never in what is written.
fn mask_c_attr_macros(src: &str) -> std::borrow::Cow<'_, str> {
    let b = src.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut out: Option<Vec<u8>> = None;
    let mut i = 0;
    while i < b.len() {
        if !ident(b[i]) || (i > 0 && ident(b[i - 1])) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < b.len() && ident(b[j]) {
            j += 1;
        }
        let w = &src[i..j];
        if C_ATTR_MACROS.contains(&w) || C_ATTR_PREFIXES.iter().any(|p| w.starts_with(p)) {
            let mut k = j;
            while k < b.len() && (b[k] == b' ' || b[k] == b'\t') {
                k += 1;
            }
            if k < b.len() && b[k] == b'(' {
                let mut depth = 0usize;
                while k < b.len() && b[k] != b'\n' {
                    if b[k] == b'(' {
                        depth += 1;
                    } else if b[k] == b')' {
                        depth -= 1;
                        if depth == 0 {
                            j = k + 1;
                            break;
                        }
                    }
                    k += 1;
                }
            }
            let o = out.get_or_insert_with(|| b.to_vec());
            for x in &mut o[i..j] {
                *x = b' ';
            }
        }
        i = j;
    }
    match out {
        // Only ASCII spans were blanked, both ends on ASCII bytes: still UTF-8.
        Some(v) => std::borrow::Cow::Owned(String::from_utf8(v).unwrap_or_else(|_| src.to_string())),
        None => std::borrow::Cow::Borrowed(src),
    }
}
