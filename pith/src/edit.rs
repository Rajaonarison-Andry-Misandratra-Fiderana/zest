//! `edit` — the atomic multi-edit verb.
//!
//! `apply` lands ONE new body in ONE file. A real change is rarely that: it rewrites
//! two functions, adds a third, deletes a helper and renames a symbol — and half of a
//! change like that, left on disk because the fourth step failed, is worse than none.
//!
//! `edit` takes a plan of such steps, resolves every one to an AST byte range BEFORE
//! writing anything, then splices them all, runs the check once, and restores every
//! touched file if it fails. Nothing partial ever lands.
//!
//! The plan is line-oriented with `<<<` / `>>>` text blocks rather than JSON, because
//! the payloads are source code: an agent writes the body verbatim, with no escaping
//! to get wrong.

use crate::lang::Lang;
use crate::model::Opts;
use crate::query;
use std::collections::HashMap;
use std::io::Read;
use std::process::Command;

type Files = [(String, String, Lang)];

/// One step of a plan, before it is resolved against the AST.
enum Op {
    /// Replace the symbol's body (`{ … }`) — the common case.
    Body { sym: String, scope: Option<String>, text: String },
    /// Replace the whole definition, signature included.
    Decl { sym: String, scope: Option<String>, text: String },
    /// Splice new text in after the symbol's definition.
    Insert { sym: String, scope: Option<String>, text: String },
    /// Remove the whole definition.
    Delete { sym: String, scope: Option<String> },
    /// Rewrite every AST identifier occurrence of `from` to `to`.
    Rename { from: String, to: String, scope: Option<String> },
    /// Write a whole new file. The one op that is not addressed by symbol, because a
    /// file that does not exist yet has none — and a change that needs a new module was
    /// otherwise a change `edit` could not land whole.
    Create { path: String, text: String },
    /// Take the whole definition out of one file and put it at the end of another —
    /// without the body ever passing through the plan. Retyping a function to move it is
    /// how a move turns into an accidental rewrite.
    Move { sym: String, scope: Option<String>, to: String },
    /// Patch a file by POSITION, not by symbol: its head (imports), its tail, or an
    /// explicit line range. The escape hatch for everything the AST cannot name — a
    /// `use` line, a match arm, a table entry, a `Cargo.toml` — kept inside the same
    /// all-or-nothing transaction as the symbol ops.
    Patch { path: String, at: Where, text: String, expect: Option<String> },
}

/// Where a path-addressed patch lands.
#[derive(Clone)]
enum Where {
    Start,
    End,
    Lines(usize, usize),
}

/// One resolved splice: replace `[start, end)` of `path` with `text`.
struct Splice {
    path: String,
    start: usize,
    end: usize,
    text: String,
    what: String, // human label for dry-run / errors
    create: bool, // this splice brings the file into existence
}

impl Splice {
    fn at(path: &str, start: usize, end: usize, text: String, what: String) -> Splice {
        Splice { path: path.to_string(), start, end, text, what, create: false }
    }
}

// ── plan parsing ────────────────────────────────────────────────────────────

/// Pull `--path P` and `--expect <text…>` out of a header line's words, leaving the
/// positional ones. `--expect` takes the REST of the line, because the text it anchors
/// on is source and source has spaces in it.
fn take_scope(line: &str) -> (Vec<String>, Option<String>, Option<String>) {
    // The anchor is cut from the RAW line, not rebuilt from split words: source has
    // runs of spaces (aligned tables, indentation) that a split/join would collapse, and
    // then the anchor could never match the line it was copied from.
    let (head, expect) = match line.find("--expect") {
        Some(i) if i == 0 || line[..i].ends_with(char::is_whitespace) => (&line[..i], Some(unquote(&line[i + "--expect".len()..]))),
        _ => (line, None),
    };
    let mut pos = Vec::new();
    let mut scope = None;
    let mut it = head.split_whitespace();
    while let Some(w) = it.next() {
        match w {
            "--path" => scope = it.next().map(|s| s.to_string()),
            _ => pos.push(w.to_string()),
        }
    }
    (pos, scope, expect)
}


/// `--expect "text"` anchors like `--expect text`: one pair of matching quotes around
/// the whole anchor is shell habit, not source. A line that really holds the quotes
/// still matches — `contains` on the inner text is only looser.
fn unquote(s: &str) -> String {
    let t = s.trim();
    for q in ['"', '\'', '`'] {
        if t.len() >= 2 && t.starts_with(q) && t.ends_with(q) {
            // Inside the quotes, `\q` and `\\` are the shell habit for a literal quote or
            // backslash — without this an anchor holding a quote could never match.
            let inner = &t[1..t.len() - 1];
            let mut out = String::with_capacity(inner.len());
            let mut chars = inner.chars().peekable();
            while let Some(c) = chars.next() {
                if c == '\\' && matches!(chars.peek(), Some(&n) if n == q || n == '\\') {
                    out.push(chars.next().unwrap());
                } else {
                    out.push(c);
                }
            }
            return out;
        }
    }
    t.to_string()
}

/// Read the `<<< … >>>` block that follows an op header. The delimiters must be alone
/// on their line, so any source text that is not itself a lone `>>>` passes through
/// byte for byte.
fn take_block(lines: &mut std::iter::Peekable<std::str::Lines>, op: &str, n: usize) -> Result<String, String> {
    // Skip blank lines between the header and the block.
    while lines.peek().map(|l| l.trim().is_empty()).unwrap_or(false) {
        lines.next();
    }
    match lines.next() {
        Some(l) if l.trim() == "<<<" => {}
        _ => {
            return Err(format!(
                "line {}: `{}` carries new source, so it needs a block on the FOLLOWING lines:\n    {} <target>\n    <<<\n    …the code, verbatim…\n    >>>",
                n, op, op
            ))
        }
    }
    let mut body = String::new();
    for l in lines.by_ref() {
        if l.trim() == ">>>" {
            return Ok(body);
        }
        body.push_str(l);
        body.push('\n');
    }
    Err(format!("line {}: `{}` block is not closed (missing >>>)", n, op))
}

/// Parse a plan into ops. Blank lines and `#` comments are ignored.
fn parse_plan(src: &str) -> Result<Vec<Op>, String> {
    let mut ops = Vec::new();
    let mut lines = src.lines().peekable();
    let mut n = 0usize;
    while let Some(raw) = lines.next() {
        n += 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (pos, scope, expect) = take_scope(line);
        let op = pos.first().map(|s| s.as_str()).unwrap_or("");
        let need = |k: usize| -> Result<(), String> {
            if pos.len() == k {
                Ok(())
            } else {
                Err(format!("line {}: `{}` takes {} argument(s), got {}", n, op, k - 1, pos.len() - 1))
            }
        };
        match op {
            "body" | "decl" | "insert" => {
                need(2)?;
                let sym = pos[1].clone();
                let text = take_block(&mut lines, op, n)?;
                ops.push(match op {
                    "body" => Op::Body { sym, scope, text },
                    "decl" => Op::Decl { sym, scope, text },
                    _ => Op::Insert { sym, scope, text },
                });
            }
            "create" | "append" | "prepend" | "lines" => {
                need(2)?;
                let target = pos[1].clone();
                let text = take_block(&mut lines, op, n)?;
                ops.push(match op {
                    "create" => Op::Create { path: target, text },
                    "append" => Op::Patch { path: target, at: Where::End, text, expect: None },
                    "prepend" => Op::Patch { path: target, at: Where::Start, text, expect: None },
                    _ => {
                        let (path, range) = split_range(&target).ok_or_else(|| {
                            format!("line {}: `lines` needs <file>:A-B (or <file>:A), got `{}`", n, target)
                        })?;
                        Op::Patch { path, at: Where::Lines(range.0, range.1), text, expect }
                    }
                });
            }
            "delete" => {
                need(2)?;
                ops.push(Op::Delete { sym: pos[1].clone(), scope });
            }
            "move" => {
                need(3)?;
                ops.push(Op::Move { sym: pos[1].clone(), scope, to: pos[2].clone() });
            }
            "rename" => {
                need(3)?;
                ops.push(Op::Rename { from: pos[1].clone(), to: pos[2].clone(), scope });
            }
            other => {
                return Err(format!(
                    "line {}: unknown op `{}` — expected body|decl|insert|delete|move|rename|create|append|prepend|lines",
                    n, other
                ))
            }
        }
    }
    if ops.is_empty() {
        return Err("empty plan (nothing to do)".into());
    }
    Ok(ops)
}

/// `file:A-B` / `file:A` → (path, (A, B)). None when the tail is not a line range, so a
/// path that merely contains a colon is not silently reinterpreted.
fn split_range(spec: &str) -> Option<(String, (usize, usize))> {
    let (p, tail) = spec.rsplit_once(':')?;
    if p.is_empty() {
        return None;
    }
    let (a, b) = match tail.split_once('-') {
        Some((a, b)) => (a.parse::<usize>().ok()?, b.parse::<usize>().ok()?),
        None => {
            let a = tail.parse::<usize>().ok()?;
            (a, a)
        }
    };
    if a == 0 || b < a {
        return None;
    }
    Some((p.to_string(), (a, b)))
}

/// Extend a span's start back to the beginning of its line when only whitespace sits in
/// front of it — so the replacement text owns that indentation.
///
/// This is what makes `body` mean the same thing in Python as in C. A Python body node
/// begins at the first statement, i.e. already four columns in, so a plan that writes its
/// block indented (the only way it reads correctly) landed it indented TWICE, and a body
/// of two statements came out with the first line deeper than the rest. In a brace
/// language the body starts at `{`, which has code before it on the line, so nothing
/// moves and nothing changes.
fn own_indent(src: &str, start: usize) -> usize {
    // A brace opens the block and carries its own position, whatever the brace style —
    // so an Allman-indented `{` on its own line must not be dragged to column zero.
    if src[start..].starts_with('{') {
        return start;
    }
    let line = src[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    if src[line..start].chars().all(|c| c == ' ' || c == '\t') {
        line
    } else {
        start
    }
}

/// The block a `body` op carries replaces the body NODE, braces included. Writing only
/// the statements is the common slip, and it lands an unbalanced file whose only symptom
/// is the syntax gate saying "check the braces" — a complaint about the result, not about
/// the cause. The shape is still known here, so add them rather than refuse: a block that
/// already opens with `{` is passed through byte-identical, and a braceless one is closed
/// at the indentation of the line the body opens on.
fn wrap_body(src: Option<&str>, start: usize, end: usize, text: &str) -> String {
    let body = text.trim_end();
    let src = match src {
        Some(s) if s[start..end].starts_with('{') && !body.trim_start().starts_with('{') => s,
        _ => return body.to_string(),
    };
    let line = src[..start].rsplit('\n').next().unwrap_or("");
    let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    format!("{{\n{}\n{}}}", body, indent)
}

/// Extend a definition's start backwards over the doc comment attached to it.
///
/// The AST node begins at `fn`, so a plain byte-range delete or move leaves the `///`
/// block stranded above nothing — and strands the moved function without its docs. Only
/// CONSECUTIVE comment lines immediately above count; a blank line ends the block, which
/// is the same rule the doc extractor uses.
fn with_doc(src: &str, start: usize, lang: Lang) -> usize {
    let hash_comments = matches!(lang, Lang::Py | Lang::Ruby);
    let mut at = src[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    // Anything but whitespace between the line start and the definition means the
    // definition does not own the line — leave the range alone.
    if !src[at..start].trim().is_empty() {
        return start;
    }
    loop {
        let prev_end = match src[..at].rfind('\n') {
            Some(i) => i,
            None => return at,
        };
        let line_start = src[..prev_end].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line = src[line_start..prev_end].trim();
        let is_comment = line.starts_with("//")
            || line.starts_with("/*")
            || line.starts_with('*')
            || line.ends_with("*/")
            || (hash_comments && line.starts_with('#'));
        if !is_comment {
            return at;
        }
        at = line_start;
    }
}

/// Byte range of lines `a..=b` (1-based, inclusive), trailing newline included, so a
/// replacement is a clean line-for-line swap rather than a join.
fn line_span(src: &str, a: usize, b: usize) -> Result<(usize, usize), String> {
    let mut start = None;
    let mut end = None;
    let mut row = 1usize;
    let mut pos = 0usize;
    for line in src.split_inclusive('\n') {
        if row == a {
            start = Some(pos);
        }
        if row == b {
            end = Some(pos + line.len());
        }
        pos += line.len();
        row += 1;
    }
    // A range that ends past the last line clamps to EOF rather than failing: appending
    // by naming a generous range is a normal thing to mean.
    let start = start.ok_or_else(|| format!("line {} is past the end of the file ({} lines)", a, row - 1))?;
    Ok((start, end.unwrap_or(src.len())))
}

// ── resolution ──────────────────────────────────────────────────────────────

/// The one definition of `sym` in the pre-resolved map, or an error naming the
/// ambiguity. Resolution failing here is what keeps the plan atomic: it happens
/// before any file is touched.
fn one_def<'a>(
    defs: &'a HashMap<String, Vec<query::DefLoc>>,
    sym: &str,
    scope: &Option<String>,
    global: Option<&str>,
) -> Result<&'a query::DefLoc, String> {
    let all = defs.get(sym).map(|v| v.as_slice()).unwrap_or(&[]);
    let in_scope = |d: &query::DefLoc| {
        [scope.as_deref(), global].into_iter().flatten().all(|f| d.path.contains(f))
    };
    let keep: Vec<&'a query::DefLoc> = all.iter().filter(|d| !d.is_proto).filter(|d| in_scope(d)).collect();
    // A declaration the grammar did not mark `proto` still carries no body. When a real
    // definition of the name also exists, that is the one every op means — otherwise
    // `body` silently aimed at the header and the only symptom was a brace complaint
    // from the syntax gate, several ops away from the cause.
    let keep: Vec<&'a query::DefLoc> = if keep.iter().any(|d| d.body.is_some()) {
        keep.into_iter().filter(|d| d.body.is_some()).collect()
    } else {
        keep
    };
    match keep.len() {
        0 => {
            // Distinguish "this name is nowhere" from "this name is only declared here":
            // the second is decl/def homonymy, and naming it is the whole diagnosis.
            let decls: Vec<String> =
                all.iter().filter(|d| in_scope(d)).map(|d| format!("{}:{}", d.path, d.start_line)).collect();
            if decls.is_empty() {
                Err(format!(
                    "no definition of '{}' found (refusing — nothing to edit) — `pith defs {}` lists every site of that name, `pith symbols {}` says whether it exists at all, and a run from outside the repo searches the wrong tree",
                    sym, sym, sym
                ))
            } else {
                Err(format!(
                    "'{}' is only DECLARED in this tree, never defined ({}) — `body` needs a definition; use `decl` to rewrite the declaration, or `pith defs {}` to see every site",
                    sym,
                    decls.join(", "),
                    sym
                ))
            }
        }
        1 => Ok(keep[0]),
        k => {
            let sites: Vec<String> = keep.iter().map(|d| format!("{}:{}", d.path, d.start_line)).collect();
            Err(format!("'{}' is ambiguous ({} definitions) — narrow with --path: {}", sym, k, sites.join(", ")))
        }
    }
}

/// Turn every op into concrete byte splices against the current tree — resolving the
/// whole plan's names in a single parse pass, so cost does not scale with op count.
fn resolve(pairs: &Files, ops: &[Op], global: Option<&str>) -> Result<Vec<Splice>, String> {
    let mut def_names: Vec<String> = Vec::new();
    let mut ident_names: Vec<String> = Vec::new();
    for op in ops {
        match op {
            Op::Body { sym, .. } | Op::Decl { sym, .. } | Op::Insert { sym, .. } | Op::Delete { sym, .. } | Op::Move { sym, .. } => {
                def_names.push(sym.clone())
            }
            Op::Create { .. } | Op::Patch { .. } => {}
            Op::Rename { from, to, .. } => {
                // `to` is looked up only to refuse a rename that would merge two symbols.
                def_names.push(to.clone());
                ident_names.push(from.clone());
            }
        }
    }
    def_names.sort();
    def_names.dedup();
    ident_names.sort();
    ident_names.dedup();
    let (defs, idents) = query::locate_for_edit(pairs, &def_names, &ident_names);

    // Source + language of a file already read by the walk — a `delete`/`move` needs
    // both to know where the definition's doc block starts.
    let file_of = |path: &str| -> Option<(&str, Lang)> {
        pairs.iter().find(|(p, _, _)| p == path).map(|(_, s, l)| (s.as_str(), *l))
    };
    let mut out: Vec<Splice> = Vec::new();
    let mut renames: Vec<Splice> = Vec::new();
    for op in ops {
        match op {
            Op::Body { sym, scope, text } => {
                let d = one_def(&defs, sym, scope, global)?;
                let (s, e) = d.body.ok_or_else(|| {
                    format!("'{}' has no body — use `decl` to replace the whole definition", sym)
                })?;
                let src = file_of(&d.path).map(|(src, _)| src);
                let text = wrap_body(src, s, e, text);
                let s = src.map(|src| own_indent(src, s)).unwrap_or(s);
                out.push(Splice::at(&d.path, s, e, text, format!("body {}", sym)));
            }
            Op::Decl { sym, scope, text } => {
                let d = one_def(&defs, sym, scope, global)?;
                out.push(Splice::at(&d.path, d.start_byte, d.end_byte, text.trim_end().to_string(), format!("decl {}", sym)));
            }
            Op::Insert { sym, scope, text } => {
                let d = one_def(&defs, sym, scope, global)?;
                out.push(Splice::at(&d.path, d.end_byte, d.end_byte, format!("\n\n{}", text.trim_end()), format!("insert after {}", sym)));
            }
            Op::Delete { sym, scope } => {
                let d = one_def(&defs, sym, scope, global)?;
                let start = file_of(&d.path).map(|(s, l)| with_doc(s, d.start_byte, l)).unwrap_or(d.start_byte);
                out.push(Splice::at(&d.path, start, d.end_byte, String::new(), format!("delete {}", sym)));
            }
            Op::Move { sym, scope, to } => {
                let d = one_def(&defs, sym, scope, global)?;
                if d.path == *to {
                    return Err(format!("'{}' is already in {} — nothing to move", sym, to));
                }
                // The text comes from the tree, not from the plan: a move must be
                // byte-identical or it is a rewrite wearing a move's name.
                let (src, lang) = file_of(&d.path).ok_or_else(|| format!("cannot re-read {}", d.path))?;
                let start = with_doc(src, d.start_byte, lang);
                let body = src
                    .get(start..d.end_byte)
                    .ok_or_else(|| format!("stale parse on {} — re-run", d.path))?
                    .to_string();
                out.push(Splice::at(&d.path, start, d.end_byte, String::new(), format!("move {} out of {}", sym, d.path)));
                // Moving into a file that does not exist yet is a normal thing to mean —
                // "pull this helper out into its own module" — so the target is created
                // rather than refused.
                let (cur, fresh) = match std::fs::read_to_string(to) {
                    Ok(t) => (t, false),
                    Err(_) => (String::new(), true),
                };
                let sep = if cur.is_empty() || cur.ends_with("\n\n") { "" } else if cur.ends_with('\n') { "\n" } else { "\n\n" };
                out.push(Splice {
                    path: to.clone(),
                    start: cur.len(),
                    end: cur.len(),
                    text: format!("{}{}\n", sep, body.trim_end()),
                    what: format!("move {} into {}{}", sym, to, if fresh { " (new file)" } else { "" }),
                    create: fresh,
                });
            }
            Op::Create { path, text } => {
                if std::path::Path::new(path).exists() {
                    return Err(format!("{} already exists — `create` refuses to clobber it (use `lines`/`decl` to change it)", path));
                }
                let mut body = text.trim_end().to_string();
                body.push('\n');
                out.push(Splice { path: path.clone(), start: 0, end: 0, text: body, what: format!("create {}", path), create: true });
            }
            Op::Patch { path, at, text, expect } => {
                let cur = std::fs::read_to_string(path)
                    .map_err(|e| format!("cannot read {}: {} (use `create` for a new file)", path, e))?;
                let (start, end, body, label) = match at {
                    Where::Start => (0, 0, format!("{}\n", text.trim_end()), format!("prepend {}", path)),
                    Where::End => {
                        let sep = if cur.is_empty() || cur.ends_with('\n') { "" } else { "\n" };
                        (cur.len(), cur.len(), format!("{}{}\n", sep, text.trim_end()), format!("append {}", path))
                    }
                    Where::Lines(a, b) => {
                        let (s, e) = line_span(&cur, *a, *b).map_err(|m| format!("{}: {}", path, m))?;
                        // A line number goes stale the moment anything above it moves, and
                        // for a file no grammar parses the syntax gate cannot catch where
                        // it landed. `--expect` is the anchor: name something on the first
                        // line and a drifted range is refused instead of silently
                        // overwriting whatever now lives there.
                        if let Some(want) = expect {
                            let got = cur[s..e].lines().next().unwrap_or("");
                            if !got.contains(want.trim()) {
                                return Err(format!(
                                    "{}:{} does not contain `{}` — it is `{}`. The range has drifted; re-read before patching",
                                    path, a, want.trim(), got.trim()
                                ));
                            }
                        }
                        let t = text.trim_end();
                        let body = if t.is_empty() { String::new() } else { format!("{}\n", t) };
                        (s, e, body, format!("lines {}:{}-{}", path, a, b))
                    }
                };
                out.push(Splice::at(path, start, end, body, label));
            }
            Op::Rename { from, to, scope } => {
                // A rename onto an existing definition silently merges two symbols —
                // refuse it, that is never what was meant.
                if defs.get(to).map(|v| v.iter().any(|d| !d.is_proto)).unwrap_or(false) {
                    return Err(format!("rename target '{}' is already defined — pick another name", to));
                }
                let empty = Vec::new();
                let sites = idents.get(from).unwrap_or(&empty);
                let kept: Vec<&query::IdentLoc> = sites
                    .iter()
                    .filter(|s| [scope.as_deref(), global].into_iter().flatten().all(|f| s.path.contains(f)))
                    .collect();
                if kept.is_empty() {
                    return Err(format!("no occurrence of '{}' found (nothing to rename)", from));
                }
                for s in kept {
                    renames.push(Splice::at(&s.path, s.start_byte, s.end_byte, to.clone(), format!("rename {}→{} :{}", from, to, s.line)));
                }
            }
        }
    }

    // A rename site sitting inside text this same plan replaces is not a conflict: the
    // new body is authoritative and already spells the name the author wants. Drop
    // those sites rather than refusing the plan — renaming a symbol *and* rewriting a
    // function that mentions it is a normal pairing, not a mistake.
    renames.retain(|r| !out.iter().any(|o| o.path == r.path && (o.start != o.end) && r.start >= o.start && r.end <= o.end));
    out.append(&mut renames);
    Ok(out)
}

// ── application ─────────────────────────────────────────────────────────────

/// Splice one file's edits into its current content, highest offset first so every
/// earlier offset stays valid. Overlapping edits are an error, not a silent mangle.
fn splice_file(orig: &str, mut edits: Vec<&Splice>, path: &str) -> Result<String, String> {
    edits.sort_by_key(|s| (s.start, s.end));
    for w in edits.windows(2) {
        if w[1].start < w[0].end {
            return Err(format!("{}: overlapping edits ({} and {}) — split the plan", path, w[0].what, w[1].what));
        }
    }
    let mut out = orig.to_string();
    for e in edits.into_iter().rev() {
        if e.end > out.len() || !out.is_char_boundary(e.start) || !out.is_char_boundary(e.end) {
            return Err(format!("{}: stale parse (file changed under us) — re-run", path));
        }
        // A deletion leaves the definition's own newline behind; take it with it.
        let mut end = e.end;
        if e.text.is_empty() && out[end..].starts_with('\n') {
            end += 1;
        }
        out.replace_range(e.start..end, &e.text);
    }
    Ok(out)
}

// ── the library entry point ─────────────────────────────────────────────────

/// One file's whole new content, next to the content it replaces, plus a label per
/// edit that produced it.
///
/// This is what the engine hands back: computed, not written. The caller decides
/// what to do with it — the CLI writes it and runs a check, an embedding agent shows
/// it to a user first. Both get the same atomicity guarantee, because the whole set
/// is computed before any of it is applied.
pub struct FileChange {
    pub path: String,
    pub before: String,
    pub after: String,
    pub edits: Vec<String>,
    /// The plan brings this file into existence — so rolling back means DELETING it,
    /// not writing an empty `before` over it.
    pub created: bool,
}

/// Parse a plan, resolve every op against the AST, and compute the new content of
/// every file it touches. **Nothing is written.**
///
/// `scope` is an optional path substring applied on top of each op's own `--path`.
/// The error is the message to show as-is: it already names what to fix.
pub fn plan_changes(pairs: &Files, plan_src: &str, scope: Option<&str>) -> Result<Vec<FileChange>, String> {
    let ops = parse_plan(plan_src)?;
    let splices = resolve(pairs, &ops, scope)?;

    // Group by file, and read each one fresh: the splices are byte offsets into the
    // content the walk parsed, so a file that moved under us must be caught here.
    let mut by_file: HashMap<&str, Vec<&Splice>> = HashMap::new();
    let mut order: Vec<&str> = Vec::new();
    for s in &splices {
        if !by_file.contains_key(s.path.as_str()) {
            order.push(s.path.as_str());
        }
        by_file.entry(s.path.as_str()).or_default().push(s);
    }
    order.sort();

    let mut out = Vec::new();
    for path in order {
        let edits = by_file[path].clone();
        // A `create` op is the one case where "cannot read" is not an error: the file is
        // supposed to be absent, and its `before` is the empty string.
        let created = edits.iter().all(|e| e.create);
        let before = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if created => {
                let _ = e;
                String::new()
            }
            Err(e) => return Err(format!("cannot read {}: {}", path, e)),
        };
        let labels: Vec<String> = edits.iter().map(|e| e.what.clone()).collect();
        let after = splice_file(&before, edits, path)?;
        // Syntax gate. New source arrives verbatim from the plan, so an unbalanced brace
        // lands as happily as a correct one and is only caught later, at the compiler —
        // or never, when no `--check` was asked for. Refusing here costs one parse per
        // touched file and keeps the tree untouched, which is the whole promise.
        if let Some(lang) = Lang::from_path(std::path::Path::new(path)) {
            let (was, now) = (query::parse_errors(&before, lang), query::parse_errors(&after, lang));
            if now > was {
                return Err(format!(
                    "{}: the result does not parse ({} syntax error(s), was {}) — check the braces in [{}]",
                    path,
                    now,
                    was,
                    labels.join(", ")
                ));
            }
        }
        out.push(FileChange { path: path.to_string(), before, after, edits: labels, created });
    }
    Ok(out)
}

/// A one-line-per-edit summary of what a plan would do — the dry-run text, and the
/// preview an agent shows before asking for confirmation.
pub fn summarize(changes: &[FileChange]) -> String {
    let total: usize = changes.iter().map(|c| c.edits.len()).sum();
    let mut s = format!("# dry-run: {} edit(s) across {} file(s)\n", total, changes.len());
    for c in changes {
        s.push_str(&c.path);
        s.push('\n');
        for e in &c.edits {
            s.push_str("  ");
            s.push_str(e);
            s.push('\n');
        }
    }
    s
}

/// Write every computed change. On the first failure the files already written are
/// restored, so a plan never lands half way.
pub fn write_changes(changes: &[FileChange]) -> Result<(), String> {
    for (i, c) in changes.iter().enumerate() {
        // A new file may name a directory that does not exist yet; making it is part of
        // creating the file, not a separate step the caller has to have done first.
        if c.created {
            if let Some(dir) = std::path::Path::new(&c.path).parent() {
                if !dir.as_os_str().is_empty() {
                    let _ = std::fs::create_dir_all(dir);
                }
            }
        }
        if let Err(e) = std::fs::write(&c.path, &c.after) {
            restore(&changes[..i]);
            return Err(format!("write failed on {}: {} → rolled back (no change)", c.path, e));
        }
    }
    Ok(())
}

/// Put every one of these files back to its `before` content.
pub fn restore(changes: &[FileChange]) {
    for c in changes {
        if c.created {
            // It did not exist before the plan; putting back an empty file would leave
            // litter a rollback is supposed to remove — as would the directories the
            // write had to make. `remove_dir` refuses a non-empty one, so walking up
            // can only ever reclaim what this plan itself created.
            let _ = std::fs::remove_file(&c.path);
            let mut dir = std::path::Path::new(&c.path).parent();
            while let Some(d) = dir {
                if d.as_os_str().is_empty() || std::fs::remove_dir(d).is_err() {
                    break;
                }
                dir = d.parent();
            }
        } else {
            let _ = std::fs::write(&c.path, &c.before);
        }
    }
}

/// Run a `--check` command, and answer whether it really passed.
///
/// A check is only worth something if a failure inside it is visible, and a plain
/// `sh -c` hides the most common one: `cargo test | tail -20` exits with `tail`'s status,
/// so a red suite reports as "applied + verified" and the edit stays on disk. `pipefail`
/// gives the pipeline the status of the first command that failed. A shell that does not
/// know the option complains into /dev/null and then runs the command exactly as before.
pub fn run_check(cmd: &str) -> bool {
    let wrapped = format!("set -o pipefail 2>/dev/null\n{}", cmd);
    matches!(Command::new("sh").arg("-c").arg(&wrapped).status(), Ok(s) if s.success())
}

/// The formatter for `path`, as a command line with the file last — or `None` when the
/// language has no formatter pith knows, or the project has not opted into one.
/// clang-format only runs under a `.clang-format`: its default style would rewrite a
/// whole C file that was never formatted by it, which is not what an edit asked for.
fn formatter_for(path: &str) -> Option<Vec<String>> {
    let p = std::path::Path::new(path);
    let up = |name: &str| p.ancestors().skip(1).map(|d| d.join(name)).find(|f| f.exists());
    let on_path = |bin: &str| {
        Command::new(bin).arg("--version").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok()
    };
    let v = |xs: &[&str]| Some(xs.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    match Lang::from_path(p)? {
        Lang::Rust => {
            // rustfmt defaults to edition 2015 and then rejects `async fn` and friends:
            // the crate's own edition is the one its code parses under.
            let edition = up("Cargo.toml")
                .and_then(|f| std::fs::read_to_string(f).ok())
                .and_then(|t| t.lines().find_map(|l| {
                    let l = l.trim();
                    l.strip_prefix("edition").map(|r| r.trim_start_matches([' ', '=']).trim().trim_matches('"').to_string())
                }))
                .unwrap_or_else(|| "2021".to_string());
            Some(vec!["rustfmt".into(), "--edition".into(), edition])
        }
        Lang::Go => v(&["gofmt", "-w"]),
        Lang::Py => if on_path("ruff") { v(&["ruff", "format", "-q"]) } else { v(&["black", "-q"]) },
        Lang::Js | Lang::Ts | Lang::Tsx => match up("node_modules/.bin/prettier") {
            Some(local) => Some(vec![local.to_string_lossy().into_owned(), "--write".into(), "--log-level".into(), "warn".into()]),
            None => v(&["prettier", "--write", "--log-level", "warn"]),
        },
        Lang::C | Lang::Cpp => up(".clang-format").and_then(|_| v(&["clang-format", "-i"])),
        _ => None,
    }
}

/// Format one file in place. `Ok(Some(tool))` = formatted, `Ok(None)` = nothing to run
/// for it, `Err` = the formatter is missing or refused the file (the edit still stands;
/// `--check` decides).
fn format_file(path: &str) -> Result<Option<String>, String> {
    let argv = match formatter_for(path) {
        Some(a) => a,
        None => return Ok(None),
    };
    let tool = argv[0].rsplit('/').next().unwrap_or(&argv[0]).to_string();
    match Command::new(&argv[0]).args(&argv[1..]).arg(path).output() {
        Ok(o) if o.status.success() => Ok(Some(tool)),
        Ok(o) => Err(format!("{} failed: {}", tool, String::from_utf8_lossy(&o.stderr).lines().next().unwrap_or("").trim())),
        Err(_) => Err(format!("{} is not installed", tool)),
    }
}

// ── the CLI shim ────────────────────────────────────────────────────────────

/// `edit --plan F [--check "cmd"] [--dry-run] [--path P]`
///
/// Resolve every op, splice every file, run the check once, and roll the whole set
/// back if it fails. Exit 0 = landed, 1 = check failed (tree restored), 2 = the plan
/// could not be resolved (nothing was written).
pub fn run_edit(pairs: &Files, opts: &Opts) -> i32 {
    let plan_src = match opts.plan.as_deref() {
        Some(f) if f != "-" => match std::fs::read_to_string(f) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("pith edit: cannot read {}: {}", f, e);
                return 2;
            }
        },
        _ => {
            let mut s = String::new();
            if std::io::stdin().read_to_string(&mut s).is_err() || s.trim().is_empty() {
                eprintln!("pith edit: no plan given (use --plan F, or pipe the plan on stdin)");
                return 2;
            }
            s
        }
    };

    let changes = match plan_changes(pairs, &plan_src, opts.path_glob.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("pith edit: {} (nothing written)", e);
            return 2;
        }
    };
    let total: usize = changes.iter().map(|c| c.edits.len()).sum();

    if opts.dry_run {
        print!("{}", summarize(&changes));
        return 0;
    }

    if let Err(e) = write_changes(&changes) {
        eprintln!("pith edit: {}", e);
        return 2;
    }
    if opts.fmt {
        for c in &changes {
            match format_file(&c.path) {
                Ok(Some(tool)) => eprintln!("pith edit: formatted {} ({})", c.path, tool),
                Ok(None) => {}
                Err(e) => eprintln!("pith edit: not formatted {}: {}", c.path, e),
            }
        }
    }

    if let Some(cmd) = &opts.check {
        if !run_check(cmd) {
            restore(&changes);
            eprintln!("pith edit: check `{}` FAILED → rolled back {} file(s) (no change)", cmd, changes.len());
            return 1;
        }
        println!("applied + verified: {} edit(s) across {} file(s) (check `{}` passed)", total, changes.len(), cmd);
        return 0;
    }
    println!("applied: {} edit(s) across {} file(s) (no check requested)", total, changes.len());
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The plan parser is the one place a malformed input could silently drop an op.
    #[test]
    fn plan_round_trip() {
        let plan = "# a comment\n\nbody add --path m.c\n<<<\n{ return a + b; }\n>>>\n\ndelete helper\nrename old new\n";
        let ops = parse_plan(plan).expect("parses");
        assert_eq!(ops.len(), 3);
        match &ops[0] {
            Op::Body { sym, scope, text } => {
                assert_eq!(sym, "add");
                assert_eq!(scope.as_deref(), Some("m.c"));
                assert_eq!(text.trim(), "{ return a + b; }");
            }
            _ => panic!("first op should be a body"),
        }
        assert!(matches!(&ops[2], Op::Rename { from, to, .. } if from == "old" && to == "new"));
        assert!(parse_plan("body add\n<<<\nx\n").is_err(), "unclosed block must fail");
        assert!(parse_plan("frobnicate x").is_err(), "unknown op must fail");
    }

    /// A `body` block that writes only the statements is the common slip. It must come
    /// back balanced, closed at the indentation of the line the body opens on — and a
    /// block that already carries its braces must come back byte-identical.
    #[test]
    fn braceless_body_gets_its_braces() {
        let src = "    fn f() {\n        old();\n    }\n";
        let start = src.find('{').unwrap();
        let end = src.rfind('}').unwrap() + 1;
        assert_eq!(wrap_body(Some(src), start, end, "        new();"), "{\n        new();\n    }");
        assert_eq!(wrap_body(Some(src), start, end, "{ new(); }"), "{ new(); }");
        // No source, or a body that does not open with a brace (Python), is left alone.
        assert_eq!(wrap_body(None, start, end, "new()"), "new()");
    }

    /// Splices land highest-offset-first, so earlier offsets stay valid.
    #[test]
    fn splices_do_not_shift_each_other() {
        let orig = "aaaa BBBB cccc\n";
        let s1 = Splice::at("f", 0, 4, "X".into(), "one".into());
        let s2 = Splice::at("f", 10, 14, "YYYYYY".into(), "two".into());
        assert_eq!(splice_file(orig, vec![&s1, &s2], "f").unwrap(), "X BBBB YYYYYY\n");
        let bad = Splice::at("f", 2, 12, "Z".into(), "three".into());
        assert!(splice_file(orig, vec![&s1, &bad], "f").is_err(), "overlap must be refused");
    }

    /// An `--expect` anchor is copied from a real line, so it must survive exactly:
    /// runs of spaces kept, `\"` read as a quote, and `--path` still parsed before it.
    #[test]
    fn expect_anchor_is_taken_verbatim() {
        let (pos, scope, exp) = take_scope(r#"lines a.rs:3-3 --path src --expect "x  =  \"y\"  // c""#);
        assert_eq!(pos, vec!["lines", "a.rs:3-3"]);
        assert_eq!(scope.as_deref(), Some("src"));
        assert_eq!(exp.as_deref(), Some(r#"x  =  "y"  // c"#));
        let (_, _, bare) = take_scope("lines a.rs:1-1 --expect install    drop");
        assert_eq!(bare.as_deref(), Some("install    drop"));
        assert_eq!(take_scope("rename a b").2, None);
    }
}
