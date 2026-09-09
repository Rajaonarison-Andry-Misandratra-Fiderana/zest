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
}

/// One resolved splice: replace `[start, end)` of `path` with `text`.
struct Splice {
    path: String,
    start: usize,
    end: usize,
    text: String,
    what: String, // human label for dry-run / errors
}

// ── plan parsing ────────────────────────────────────────────────────────────

/// Pull `--path P` out of a header line's words, leaving the positional ones.
fn take_scope(words: Vec<&str>) -> (Vec<String>, Option<String>) {
    let mut pos = Vec::new();
    let mut scope = None;
    let mut it = words.into_iter();
    while let Some(w) = it.next() {
        if w == "--path" {
            scope = it.next().map(|s| s.to_string());
        } else {
            pos.push(w.to_string());
        }
    }
    (pos, scope)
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
        _ => return Err(format!("line {}: `{}` needs a <<< … >>> text block", n, op)),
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
        let (pos, scope) = take_scope(line.split_whitespace().collect());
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
            "delete" => {
                need(2)?;
                ops.push(Op::Delete { sym: pos[1].clone(), scope });
            }
            "rename" => {
                need(3)?;
                ops.push(Op::Rename { from: pos[1].clone(), to: pos[2].clone(), scope });
            }
            other => {
                return Err(format!(
                    "line {}: unknown op `{}` — expected body|decl|insert|delete|rename",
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
    let keep: Vec<&query::DefLoc> = all
        .iter()
        .filter(|d| !d.is_proto)
        .filter(|d| [scope.as_deref(), global].into_iter().flatten().all(|f| d.path.contains(f)))
        .collect();
    match keep.len() {
        0 => Err(format!("no definition of '{}' found (refusing — nothing to edit)", sym)),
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
            Op::Body { sym, .. } | Op::Decl { sym, .. } | Op::Insert { sym, .. } | Op::Delete { sym, .. } => {
                def_names.push(sym.clone())
            }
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

    let mut out: Vec<Splice> = Vec::new();
    let mut renames: Vec<Splice> = Vec::new();
    for op in ops {
        match op {
            Op::Body { sym, scope, text } => {
                let d = one_def(&defs, sym, scope, global)?;
                let (s, e) = d.body.ok_or_else(|| {
                    format!("'{}' has no body — use `decl` to replace the whole definition", sym)
                })?;
                out.push(Splice { path: d.path.clone(), start: s, end: e, text: text.trim_end().to_string(), what: format!("body {}", sym) });
            }
            Op::Decl { sym, scope, text } => {
                let d = one_def(&defs, sym, scope, global)?;
                out.push(Splice { path: d.path.clone(), start: d.start_byte, end: d.end_byte, text: text.trim_end().to_string(), what: format!("decl {}", sym) });
            }
            Op::Insert { sym, scope, text } => {
                let d = one_def(&defs, sym, scope, global)?;
                out.push(Splice {
                    path: d.path.clone(),
                    start: d.end_byte,
                    end: d.end_byte,
                    text: format!("\n\n{}", text.trim_end()),
                    what: format!("insert after {}", sym),
                });
            }
            Op::Delete { sym, scope } => {
                let d = one_def(&defs, sym, scope, global)?;
                out.push(Splice { path: d.path.clone(), start: d.start_byte, end: d.end_byte, text: String::new(), what: format!("delete {}", sym) });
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
                    renames.push(Splice { path: s.path.clone(), start: s.start_byte, end: s.end_byte, text: to.clone(), what: format!("rename {}→{} :{}", from, to, s.line) });
                }
            }
        }
    }

    // A rename site sitting inside text this same plan replaces is not a conflict: the
    // new body is authoritative and already spells the name the author wants. Drop
    // those sites rather than refusing the plan — renaming a symbol *and* rewriting a
    // function that mentions it is a normal pairing, not a mistake.
    renames.retain(|r| !out.iter().any(|o| o.path == r.path && !(o.start == o.end) && r.start >= o.start && r.end <= o.end));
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
        let before = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {}", path, e))?;
        let edits = by_file[path].clone();
        let labels: Vec<String> = edits.iter().map(|e| e.what.clone()).collect();
        let after = splice_file(&before, edits, path)?;
        out.push(FileChange { path: path.to_string(), before, after, edits: labels });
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
        let _ = std::fs::write(&c.path, &c.before);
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

    if let Some(cmd) = &opts.check {
        let status = Command::new("sh").arg("-c").arg(cmd).status();
        if !matches!(status, Ok(s) if s.success()) {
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

    /// Splices land highest-offset-first, so earlier offsets stay valid.
    #[test]
    fn splices_do_not_shift_each_other() {
        let orig = "aaaa BBBB cccc\n";
        let s1 = Splice { path: "f".into(), start: 0, end: 4, text: "X".into(), what: "one".into() };
        let s2 = Splice { path: "f".into(), start: 10, end: 14, text: "YYYYYY".into(), what: "two".into() };
        assert_eq!(splice_file(orig, vec![&s1, &s2], "f").unwrap(), "X BBBB YYYYYY\n");
        let bad = Splice { path: "f".into(), start: 2, end: 12, text: "Z".into(), what: "three".into() };
        assert!(splice_file(orig, vec![&s1, &bad], "f").is_err(), "overlap must be refused");
    }
}
