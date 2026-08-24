//! `grove check` — prove the documentation against the code.
//!
//! `pith verify` proves claims about code. This proves claims about code that live in
//! PROSE, which is where they rot fastest: a symbol gets renamed and every markdown file
//! that named it is now lying, silently, forever. Nothing in a normal toolchain catches
//! that — a compiler never reads the README, and a spell-checker cannot tell
//! `build_graph` from `build_grph`.
//!
//! Three checks, all deterministic, all sourced:
//!   * every backticked identifier in a markdown file must have a definition;
//!   * every `path:line` citation must point at a line that exists;
//!   * a doc block that names a parameter the signature no longer has has drifted.
//!
//! Exit 1 means the documentation lies. That is the point: it makes docs testable, so
//! `grove check` belongs in the same breath as `cargo test`.
//!
//! Every filter here is tuned for PRECISION over recall. A false REFUTED teaches an
//! agent to distrust the tool, and that is the one failure it cannot recover from; a
//! missed stale citation only leaves things as they already were. So:
//!
//!   * a backticked token is checked only if it looks like a code identifier — it
//!     carries an underscore or a `()` suffix. lowerCamelCase is checked too, but only in
//!     a repo that actually defines lowerCamelCase symbols. PascalCase is never checked:
//!     `SymbolDoc` and `JavaScript` are the same shape, and reporting a proper noun as a
//!     missing symbol is exactly the false REFUTED that costs the tool its credibility.
//!   * fenced code blocks are skipped — they routinely name symbols from other projects.
//!   * parameter drift is reported ONLY from an explicit `@param` / `\param` / `@arg`
//!     tag. A doc that merely opens with a backticked usage string
//!     (`/// `brief <sym>` — the dossier…`) is not naming a parameter, and treating it
//!     as one produced a wall of false findings.

use pith::model::Opts;
use pith::query;
use std::collections::HashSet;

type Files = Vec<(String, String, pith::lang::Lang)>;

/// One thing the docs say that the code does not support.
pub struct Finding {
    pub at: String,      // file.md:line, or the symbol's own site for API findings
    pub kind: &'static str,
    pub claim: String,
    pub detail: String,
}

pub fn run(pairs: &Files, args: &[String], opts: &Opts, api: bool) -> i32 {
    let targets = if args.is_empty() { tracked_markdown() } else { args.to_vec() };
    if targets.is_empty() && !api {
        eprintln!("grove check: no markdown files given and none tracked by git — name them, or use --api to check the code side only");
        return 2;
    }

    // ONE walk for the whole run. Every check below reads from these two indexes; asking
    // pith per symbol would re-parse the tree once per citation.
    let index = SymbolIndex::build(pairs);
    let all = query::all_symbol_docs(pairs);

    let mut findings: Vec<Finding> = Vec::new();
    let mut checked_tokens = 0usize;
    for path in &targets {
        let src = match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("grove check: {}: {}", path, e);
                return 2;
            }
        };
        let (n, mut f) = check_markdown(&index, path, &src);
        checked_tokens += n;
        findings.append(&mut f);
    }

    let mut drifted = drift_findings(&all);
    findings.append(&mut drifted);

    let mut undocumented = if api { undocumented_api(&query::build_graph(pairs), &all) } else { Vec::new() };
    let undocumented_n = undocumented.len();
    findings.append(&mut undocumented);

    if opts.json {
        let j = pith::output::jstr;
        for f in &findings {
            println!(
                r#"{{"verdict":"REFUTED","at":{},"kind":{},"claim":{},"detail":{}}}"#,
                j(&f.at), j(f.kind), j(&f.claim), j(&f.detail)
            );
        }
        println!(r#"{{"files":{},"citations":{},"findings":{}}}"#, targets.len(), checked_tokens, findings.len());
        return if findings.is_empty() { 0 } else { 1 };
    }

    if findings.is_empty() {
        println!(
            "CONFIRMED  {} citation(s) across {} file(s) — every symbol cited exists, every location resolves.",
            checked_tokens,
            targets.len()
        );
        return 0;
    }
    for f in &findings {
        println!("REFUTED  {}  [{}]  {}", f.at, f.kind, f.claim);
        println!("         → {}", f.detail);
    }
    eprintln!(
        "grove check: {} finding(s) over {} citation(s) in {} file(s){}.",
        findings.len(),
        checked_tokens,
        targets.len(),
        if undocumented_n > 0 { format!(", {} of them undocumented public API", undocumented_n) } else { String::new() }
    );
    eprintln!("DECIDE:");
    eprintln!("  • fix the DOC, not the code — a REFUTED citation means the prose is stale, unless the symbol was deleted by mistake.");
    eprintln!("  • confirm any single one with `zest pith verify exists <symbol>` (exit 1 = it really is gone).");
    1
}

/// Markdown files git tracks — the default target set, so `grove check` with no
/// arguments checks everything the project actually ships.
fn tracked_markdown() -> Vec<String> {
    if !peel::git::in_repo() {
        return Vec::new();
    }
    peel::git::run(&["ls-files", "*.md"])
        .map(|o| o.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default()
}

/// Scan one markdown file. Returns (citations checked, findings).
fn check_markdown(index: &SymbolIndex, path: &str, src: &str) -> (usize, Vec<Finding>) {
    let mut findings = Vec::new();
    let mut checked = 0usize;
    let mut in_fence = false;

    for (i, line) in src.lines().enumerate() {
        let lineno = i + 1;
        let t = line.trim_start();
        // Fenced blocks are code samples, not claims about this repo — they routinely
        // name symbols from other projects, so checking them would be pure noise.
        if t.starts_with("```") || t.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        for token in backticked(line) {
            if let Some((file, n)) = citation(&token) {
                checked += 1;
                if let Some(d) = bad_citation(&file, n) {
                    findings.push(Finding {
                        at: format!("{}:{}", path, lineno),
                        kind: "bad-location",
                        claim: token.clone(),
                        detail: d,
                    });
                }
                continue;
            }
            let ident = match index.identifier(&token) {
                Some(id) => id,
                None => continue,
            };
            checked += 1;
            if index.has(&ident) {
                continue;
            }
            findings.push(Finding {
                at: format!("{}:{}", path, lineno),
                kind: "no-such-symbol",
                claim: ident.clone(),
                detail: index.near_miss(&ident),
            });
        }
    }
    (checked, findings)
}

/// The contents of every `…` span on a line. Double-backtick spans are handled by the
/// same scan: the inner text simply starts and ends with a backtick, which `identifier`
/// then rejects.
fn backticked(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        match after.find('`') {
            Some(end) => {
                out.push(after[..end].to_string());
                rest = &after[end + 1..];
            }
            None => break,
        }
    }
    out
}

/// A `path:line` citation, if the token is one.
fn citation(token: &str) -> Option<(String, usize)> {
    let (path, line) = token.rsplit_once(':')?;
    let n: usize = line.parse().ok()?;
    // A path, not a namespaced symbol (`Foo::bar` has no dot and no slash).
    if !path.contains('/') && !path.contains('.') {
        return None;
    }
    Some((path.to_string(), n))
}

/// Why this `path:line` does not resolve — or None if it does.
fn bad_citation(path: &str, line: usize) -> Option<String> {
    match std::fs::read_to_string(path) {
        Err(_) => Some(format!("no such file: {}", path)),
        Ok(c) => {
            let n = c.lines().count();
            if line == 0 || line > n {
                Some(format!("{} has {} lines — line {} does not exist", path, n, line))
            } else {
                None
            }
        }
    }
}

/// Every symbol this tree defines, read once.
///
/// `pith verify exists` does a two-step lookup per name — the function/type locator, then
/// the broad symbol index that also holds fields and enum constants. Doing that per
/// backticked token would re-parse the repo once per citation, so grove takes the broad
/// index (a superset of the locator's) in a single pass and answers from a set.
struct SymbolIndex {
    names: HashSet<String>,
    /// Does this codebase name things in camelCase at all? Decides whether a camelCase
    /// token in prose is a claim about the code or just a proper noun.
    has_camel: bool,
}

impl SymbolIndex {
    fn build(pairs: &Files) -> SymbolIndex {
        // An empty needle matches every name — the whole index, one walk.
        let names: HashSet<String> = query::find_symbols(pairs, "", false).into_iter().map(|s| s.name).collect();
        let has_camel = names.iter().any(|n| is_camel(n));
        SymbolIndex { names, has_camel }
    }

    fn has(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    /// The identifier a backticked token names, if it plausibly names one at all.
    ///
    /// Conservative on purpose — see the module doc. A token qualifies only if, after
    /// stripping call parens and reference sigils, it is a single bare identifier AND it
    /// carries a code-shaped marker: an underscore, the `()` it arrived with, or
    /// lowerCamelCase in a repo that uses it. `zest`, `grep`, `json` and `JavaScript` are
    /// prose; `build_graph`, `main()` and (in a JS repo) `findSymbols` are claims.
    fn identifier(&self, token: &str) -> Option<String> {
        let t = token.trim();
        if t.is_empty() || t.contains(char::is_whitespace) {
            return None;
        }
        let had_parens = t.ends_with("()");
        let t = t.strip_suffix("()").unwrap_or(t);
        let t = t.trim_start_matches(['&', '*', '#', '$', '@']);
        // Receiver-qualified (`listener->notify()`, `obj.field`): the receiver's type is
        // unknown, so the name may legitimately belong to something outside this tree.
        // Checking the tail alone turned illustrative snippets into false REFUTEDs.
        if t.contains("->") || t.contains('.') {
            return None;
        }
        // A module path (`query::build_graph`) does name a symbol here; a type path
        // (`Vec::new`) names somebody else's. Case tells them apart, same rule the module
        // graph uses.
        let t = match t.rsplit_once("::") {
            Some((head, tail)) => {
                let seg = head.rsplit("::").next().unwrap_or(head);
                if seg.chars().next().map(|c| c.is_ascii_uppercase()).unwrap_or(true) {
                    return None;
                }
                tail
            }
            None => t,
        };
        if t.len() < 3 || !is_bare_identifier(t) {
            return None;
        }
        if had_parens || t.contains('_') || (self.has_camel && is_camel(t)) {
            Some(t.to_string())
        } else {
            None
        }
    }

    /// What the writer probably meant — the real symbols whose names contain this one, or
    /// a flat statement that there are none. Turning "wrong" into "wrong, try this" is
    /// what makes the finding actionable instead of merely correct.
    fn near_miss(&self, name: &str) -> String {
        // Drop the last couple of characters so a typo at the end still matches.
        let stem = if name.len() > 5 { &name[..name.len() - 2] } else { name };
        let mut near: Vec<&str> = self
            .names
            .iter()
            .map(|s| s.as_str())
            .filter(|n| *n != name && n.contains(stem))
            .collect();
        near.sort_unstable();
        near.truncate(3);
        if near.is_empty() {
            "no definition found anywhere in this tree — the symbol does not exist".to_string()
        } else {
            format!("no definition found — did you mean {}?", near.join(", "))
        }
    }
}

/// lowerCamelCase — `findSymbols`, `buildGraph`. Leading-uppercase PascalCase is NOT
/// camel here: `SymbolDoc` and `JavaScript` have the same shape, and a proper noun in
/// prose must never be reported as a missing symbol.
fn is_camel(s: &str) -> bool {
    s.chars().next().map(|c| c.is_ascii_lowercase()).unwrap_or(false)
        && s.chars().skip(1).any(|c| c.is_ascii_uppercase())
}

// ── code-side checks ────────────────────────────────────────────────────────

/// Doc blocks that name a parameter the signature no longer has.
///
/// Zero-noise by construction: it only looks at symbols that ARE documented, and only
/// reports a name the doc presents as a parameter (`@param x`, `# Arguments` style, or a
/// backticked `x`) which the current parameter list does not contain. A rename that
/// updated the code and not the doc is exactly this shape.
fn drift_findings(all: &[query::SymbolDoc]) -> Vec<Finding> {
    let mut out = Vec::new();
    for def in all {
        if def.is_proto || def.params.is_empty() {
            continue;
        }
        let doc = match &def.doc {
            Some(doc) => doc,
            None => continue,
        };
        for named in doc_param_names(doc) {
            if !def.params.contains(&named) {
                out.push(Finding {
                    at: format!("{}:{}", def.path, def.line),
                    kind: "param-drift",
                    claim: format!("{} documents a parameter `{}`", def.name, named),
                    detail: format!("the signature takes ({}) — `{}` is not one of them", def.params.join(", "), named),
                });
            }
        }
    }
    out.sort_by(|a, b| a.at.cmp(&b.at));
    out.dedup_by(|a, b| a.at == b.at && a.claim == b.claim);
    out
}

/// Names a doc block presents AS PARAMETERS — `@param x`, `\param x`, `* x -` or a
/// leading backticked `x` on its own line. Anything looser would flag ordinary prose
/// that happens to mention a word.
fn doc_param_names(doc: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in doc.lines() {
        let t = line.trim().trim_start_matches("* ").trim_start();
        let rest = match t
            .strip_prefix("@param")
            .or_else(|| t.strip_prefix("\\param"))
            .or_else(|| t.strip_prefix("@arg"))
        {
            Some(r) => r.trim_start(),
            None => continue,
        };
        // `@param {Type} name` (JSDoc) — step over the brace-wrapped type.
        let rest = match rest.strip_prefix('{') {
            Some(after) => after.split_once('}').map(|(_, r)| r.trim_start()).unwrap_or(after),
            None => rest,
        };
        let word = match rest.split_whitespace().next() {
            Some(w) => w.trim_matches(['`', '*', ',', ':', '-']),
            None => continue,
        };
        // Only a bare identifier is a parameter name. Anything with a bracket, a pipe or
        // a space in it is a usage string, and usage strings are not claims about a
        // signature.
        if !is_bare_identifier(word) {
            continue;
        }
        let w = word.to_string();
        if !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// A single unqualified identifier and nothing else — the only shape a parameter name
/// can have.
fn is_bare_identifier(s: &str) -> bool {
    !s.is_empty()
        && s.chars().next().map(|c| c.is_ascii_alphabetic() || c == '_').unwrap_or(false)
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Exported symbols with no doc block at all — the public surface a reader meets first.
/// Behind `--api` because, unlike the other two checks, this is a coverage report and
/// can be legitimately long in a young codebase.
fn undocumented_api(g: &query::Graph, all: &[query::SymbolDoc]) -> Vec<Finding> {
    let exported: std::collections::HashSet<&str> = g.exported_names().into_iter().collect();
    let mut out = Vec::new();
    for def in all {
        if def.is_proto || def.doc.is_some() || !exported.contains(def.name.as_str()) {
            continue;
        }
        out.push(Finding {
            at: format!("{}:{}", def.path, def.line),
            kind: "undocumented-api",
            claim: format!("{} is public API with no doc block", def.name),
            detail: format!("gather the facts with `zest grove doc {}`, then write it", def.name),
        });
    }
    out.sort_by(|a, b| a.at.cmp(&b.at));
    out
}
