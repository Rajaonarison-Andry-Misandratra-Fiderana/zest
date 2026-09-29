//! The deterministic verbs that turn pith from a search tool into an agent substrate:
//! `verify` (prove-or-reject a claim against ground truth), `apply` (land a
//! symbol-located edit + compile/rollback), `history` (who/when changed a symbol).
//! All share the same AST engine; none involves an LLM.

use crate::lang::Lang;
use crate::model::Opts;
use crate::query::{self, Cmd};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::process::Command;

type Files = [(String, String, Lang)];

fn ok(json: bool, verdict: &str, claim: &str, evidence: &str) -> i32 {
    if json {
        println!(
            r#"{{"verdict":"{}","claim":"{}","evidence":"{}"}}"#,
            verdict,
            claim.replace('"', "'"),
            evidence.replace('"', "'")
        );
    } else {
        println!("{}  {}{}", verdict, claim, if evidence.is_empty() { String::new() } else { format!("  ({})", evidence) });
    }
    match verdict {
        "CONFIRMED" => 0,
        "REFUTED" => 1,
        _ => 0, // UNVERIFIABLE is not a failure
    }
}

// ── verify ──────────────────────────────────────────────────────────────────

/// `verify <exists|calls|writes|cite> …` — check a factual claim the model made
/// against the code itself. Exit 0 CONFIRMED, 1 REFUTED, 2 usage.
pub fn run_verify(pairs: &Files, args: &[String], opts: &Opts) -> i32 {
    let sub = match args.first() {
        Some(s) => s.as_str(),
        None => {
            eprintln!("pith verify <exists|calls|writes|cite> …");
            return 2;
        }
    };
    let rest = &args[1..];
    match sub {
        "exists" | "exist" | "symbol" => {
            let sym = match rest.first() {
                Some(s) => s,
                None => return usage("verify exists <symbol>"),
            };
            let locs = query::locate_symbol(pairs, sym);
            if let Some(l) = locs.iter().find(|d| !d.is_proto).or_else(|| locs.first()) {
                let ev = format!("{}:{}", l.path, l.start_line);
                return ok(opts.json, "CONFIRMED", &format!("{} is defined", sym), &ev);
            }
            // Backstop: `locate_symbol` is function/type-scoped. Before calling a symbol
            // hallucinated, check the BROAD index — a struct field / enum constant /
            // macro / property is a real symbol too, just not a callable definition.
            let syms = query::find_symbols(pairs, sym, true);
            if let Some(s) = syms.first() {
                let ev = format!("{}:{} ({})", s.path, s.line, friendly(&s.kind));
                ok(opts.json, "CONFIRMED", &format!("{} is defined", sym), &ev)
            } else {
                ok(opts.json, "REFUTED", &format!("{} is defined", sym), "no definition found — likely hallucinated")
            }
        }
        "calls" | "call" => {
            let (a, b) = match (rest.first(), rest.get(1)) {
                (Some(a), Some(b)) => (a, b),
                _ => return usage("verify calls <caller> <callee>"),
            };
            match query::verify_call(pairs, a, b) {
                Some((p, l)) => ok(opts.json, "CONFIRMED", &format!("{} calls {}", a, b), &format!("{}:{}", p, l)),
                None => ok(opts.json, "REFUTED", &format!("{} calls {}", a, b), "no direct call found"),
            }
        }
        "writes" | "write" => {
            let sym = match rest.first() {
                Some(s) => s,
                None => return usage("verify writes <symbol>"),
            };
            let prep = query::prepare(Cmd::Writes(sym.clone()));
            let mut ev = String::new();
            for (label, src, lang) in pairs {
                let hits = query::search_file(label, src, *lang, &prep, opts);
                if let Some(h) = hits.first() {
                    ev = format!("{}:{}", h.path, h.line);
                    break;
                }
            }
            if ev.is_empty() {
                ok(opts.json, "REFUTED", &format!("{} is mutated", sym), "no write found")
            } else {
                ok(opts.json, "CONFIRMED", &format!("{} is mutated", sym), &ev)
            }
        }
        // cite <path:line> <substring…> — does that line really contain the text?
        "cite" => {
            let loc = match rest.first() {
                Some(s) => s,
                None => return usage("verify cite <path:line> <substring>"),
            };
            let want = rest[1..].join(" ");
            let (path, line) = match loc.rsplit_once(':').and_then(|(p, l)| l.parse::<usize>().ok().map(|n| (p, n))) {
                Some(v) => v,
                None => return usage("verify cite <path:line> <substring>"),
            };
            let content = match std::fs::read_to_string(path) {
                Ok(c) => c,
                Err(_) => return ok(opts.json, "REFUTED", &format!("{} contains \"{}\"", loc, want), "file unreadable"),
            };
            match content.lines().nth(line.saturating_sub(1)) {
                Some(l) if l.contains(&want) => ok(opts.json, "CONFIRMED", &format!("{} contains \"{}\"", loc, want), l.trim()),
                Some(l) => ok(opts.json, "REFUTED", &format!("{} contains \"{}\"", loc, want), &format!("line is: {}", l.trim())),
                None => ok(opts.json, "REFUTED", &format!("{} contains \"{}\"", loc, want), "line out of range"),
            }
        }
        other => {
            eprintln!("pith verify: unknown check '{}' (exists|calls|writes|cite)", other);
            2
        }
    }
}

fn usage(msg: &str) -> i32 {
    eprintln!("pith {}", msg);
    2
}

/// Map a raw AST capture name to an agent-facing kind word.
pub fn friendly(kind: &str) -> &str {
    match kind {
        "fn" => "function",
        "proto" => "prototype",
        "struct" | "union" | "enum" | "class" | "interface" | "trait" | "agg" => "type",
        "namespace" | "module" | "mod" => "namespace",
        "typedef" | "td" => "typedef",
        "macro" => "macro",
        "field" => "field",
        "enumconst" => "enum-const",
        "const" => "const",
        _ => "symbol",
    }
}

/// Say so when the queried name is several different functions.
///
/// The graph now keeps them apart, so the answer is the union of all of them — correct,
/// but not necessarily what was asked. Naming the sites turns a silently-merged answer
/// into one the caller can narrow with `--path`.
pub fn note_homonyms(g: &query::Graph, name: &str, opts: &Opts) {
    if opts.json {
        return;
    }
    let sites = g.homonyms(name);
    if sites.is_empty() {
        return;
    }
    let shown: Vec<String> = sites.iter().take(5).map(|(p, l)| format!("{}:{}", p, l)).collect();
    eprintln!(
        "pith: '{}' is defined {} times ({}{}) — this answer covers all of them; narrow with --path",
        name,
        sites.len(),
        shown.join(", "),
        if sites.len() > shown.len() { format!(", … +{}", sites.len() - shown.len()) } else { String::new() }
    );
}

// ── symbols ───────────────────────────────────────────────────────────────────

/// `symbols <substr>` — every DEFINED symbol whose name contains the substring, with
/// its kind and site. The "did you mean" surface: when an exact name misses, this shows
/// the real neighbours (fields, macros, enum constants included) instead of a dead end.
pub fn run_symbols(pairs: &Files, needle: &str, opts: &Opts) -> i32 {
    let hits = query::find_symbols(pairs, needle, false);
    if opts.count {
        println!("{}", hits.len());
        return if hits.is_empty() { 1 } else { 0 };
    }
    if hits.is_empty() {
        eprintln!("pith symbols: no defined symbol name contains '{}'", needle);
        return 1;
    }
    let shown = hits.len().min(opts.budget);
    for h in hits.iter().take(shown) {
        if opts.json {
            println!(r#"{{"name":"{}","kind":"{}","at":"{}:{}"}}"#, h.name, friendly(&h.kind), h.path, h.line);
        } else {
            println!("{}\t{}\t{}:{}", h.name, friendly(&h.kind), h.path, h.line);
        }
    }
    if hits.len() > shown {
        println!("… +{} more (raise --budget)", hits.len() - shown);
    }
    0
}

// ── apply ───────────────────────────────────────────────────────────────────

/// `apply <symbol> --body-file F [--decl] [--path P] [--check "cmd"] [--dry-run]`
/// Replace the located symbol's body (or whole definition with --decl) with new text,
/// then optionally run a check command and roll back on failure. The AI never edits by
/// line number or context match — the byte range comes from the AST.
pub fn run_apply(pairs: &Files, sym: &str, opts: &Opts) -> i32 {
    let mut locs: Vec<_> = query::locate_symbol(pairs, sym).into_iter().filter(|d| !d.is_proto).collect();
    if let Some(pf) = &opts.path_glob {
        locs.retain(|d| d.path.contains(pf.as_str()));
    }
    if locs.is_empty() {
        eprintln!("pith apply: no definition of '{}' found (refusing — nothing to edit)", sym);
        return 1;
    }
    if locs.len() > 1 {
        eprintln!("pith apply: '{}' is ambiguous ({} definitions) — narrow with --path:", sym, locs.len());
        for d in &locs {
            eprintln!("  {}:{}", d.path, d.start_line);
        }
        return 2;
    }
    let loc = &locs[0];
    let span = if opts.use_decl {
        (loc.start_byte, loc.end_byte)
    } else {
        match loc.body {
            Some(b) => b,
            None => {
                eprintln!("pith apply: '{}' has no body — use --decl to replace the whole definition", sym);
                return 2;
            }
        }
    };

    // New text: from --body-file, or stdin.
    let newtext = match &opts.body_file {
        Some(f) => match std::fs::read_to_string(f) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("pith apply: cannot read {}: {}", f, e);
                return 2;
            }
        },
        None => {
            let mut s = String::new();
            if std::io::stdin().read_to_string(&mut s).is_err() || s.is_empty() {
                eprintln!("pith apply: no new body given (use --body-file F or pipe it on stdin)");
                return 2;
            }
            s
        }
    };
    let newtext = newtext.trim_end_matches('\n');

    let orig = match std::fs::read_to_string(&loc.path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("pith apply: cannot read {}: {}", loc.path, e);
            return 2;
        }
    };
    if span.1 > orig.len() || !orig.is_char_boundary(span.0) || !orig.is_char_boundary(span.1) {
        eprintln!("pith apply: stale index for {} (file changed since parse) — re-run", loc.path);
        return 2;
    }
    // A body that starts its own line owns that line's indentation — see `own_indent`
    // in edit.rs. Without this, replacing a Python body indents it twice.
    let start = {
        let ls = orig[..span.0].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let brace = orig[span.0..].starts_with('{');
        if !opts.use_decl && !brace && orig[ls..span.0].chars().all(|c| c == ' ' || c == '\t') { ls } else { span.0 }
    };
    let spliced = format!("{}{}{}", &orig[..start], newtext, &orig[span.1..]);

    // Same syntax gate as `edit`: a body with an unbalanced brace writes as happily as a
    // correct one, and without a `--check` nothing would ever catch it.
    if let Some(lang) = crate::lang::Lang::from_path(std::path::Path::new(&loc.path)) {
        let (was, now) = (query::parse_errors(&orig, lang), query::parse_errors(&spliced, lang));
        if now > was {
            eprintln!(
                "pith apply: the result does not parse ({} syntax error(s), was {}) — check the braces (nothing written)",
                now, was
            );
            return 2;
        }
    }

    if opts.dry_run {
        println!("# dry-run: {} {} at {}:{}", if opts.use_decl { "definition" } else { "body" }, sym, loc.path, loc.start_line);
        println!("--- current ---\n{}", &orig[start..span.1]);
        println!("--- proposed ---\n{}", newtext);
        return 0;
    }

    if let Err(e) = std::fs::write(&loc.path, &spliced) {
        eprintln!("pith apply: write failed: {}", e);
        return 2;
    }

    if let Some(cmd) = &opts.check {
        let good = crate::edit::run_check(cmd);
        if !good {
            // roll back — the edit did not pass the check, so it never lands.
            let _ = std::fs::write(&loc.path, &orig);
            eprintln!("pith apply: check `{}` FAILED → rolled back {} (no change)", cmd, loc.path);
            return 1;
        }
        println!("applied + verified: {} {} at {}:{} (check `{}` passed)", if opts.use_decl { "definition" } else { "body" }, sym, loc.path, loc.start_line, cmd);
        return 0;
    }
    println!("applied: {} {} at {}:{} (no check requested)", if opts.use_decl { "definition" } else { "body" }, sym, loc.path, loc.start_line);
    0
}

// ── brief ───────────────────────────────────────────────────────────────────

/// `brief <sym>` — the whole decision-relevant picture of a symbol in ONE call:
/// signature + doc, what it calls, who calls it (with sites), blast radius + test
/// coverage. Replaces the sig+calls+callers+impact round-trips an agent would
/// otherwise chain — so it decides in one look instead of five.
pub fn run_brief(pairs: &Files, sym: &str, opts: &Opts) -> i32 {
    // Signature + doc, reusing the sig engine (gated + fast).
    let sig_prep = query::prepare(Cmd::Sig(sym.to_string()));
    let mut sig_hit: Option<PithHit> = None;
    for (label, src, lang) in pairs {
        for h in query::search_file(label, src, *lang, &sig_prep, opts) {
            if h.rank == 0 {
                sig_hit = Some((h.path.clone(), h.line, h.text.clone(), h.extra.clone()));
                break;
            }
            sig_hit.get_or_insert((h.path.clone(), h.line, h.text.clone(), h.extra.clone()));
        }
        if sig_hit.as_ref().map(|s| s.3.is_some()).unwrap_or(false) {
            break;
        }
    }

    let g = query::build_graph(pairs);
    note_homonyms(&g, sym, opts);
    let callees = g.callees(sym);
    let callers = g.callers(sym);
    let (impact, covered) = g.impact(sym);

    if sig_hit.is_none() && callers.is_empty() && callees.is_empty() && g.def_site(sym).is_none() {
        eprintln!("pith brief: '{}' not found (no definition, no calls)", sym);
        return 1;
    }

    if opts.json {
        let list = |v: &[(String, String, usize)]| -> String {
            v.iter().map(|(n, p, l)| format!(r#"{{"name":"{}","at":"{}:{}"}}"#, n, p, l)).collect::<Vec<_>>().join(",")
        };
        let (sp, sl, st) = sig_hit.as_ref().map(|s| (s.0.clone(), s.1, s.2.clone())).unwrap_or_default();
        println!(
            r#"{{"symbol":"{}","site":"{}:{}","sig":"{}","calls":[{}],"callers":[{}],"impact":{},"depth":{},"tested":{}}}"#,
            sym, sp, sl, st.replace('"', "'"),
            callees.iter().map(|(n, _, _)| format!("\"{}\"", n)).collect::<Vec<_>>().join(","),
            list(&callers),
            impact.len(), impact.iter().map(|(_, d)| *d).max().unwrap_or(0), covered,
        );
        return 0;
    }

    // text: dense dossier
    let head = sig_hit.as_ref().map(|s| format!("{}:{}", s.0, s.1)).or_else(|| g.def_site(sym).map(|(p, l)| format!("{}:{}", p, l))).unwrap_or_default();
    println!("{}  ({})", sym, head);
    if let Some((_, _, text, doc)) = &sig_hit {
        println!("  sig     {}{}", text, doc.as_ref().map(|d| format!("   — {}", d)).unwrap_or_default());
    }
    if !callees.is_empty() {
        let names: Vec<&str> = callees.iter().map(|(n, _, _)| n.as_str()).collect();
        println!("  calls   {}", cap_join(&names, 20));
    }
    if callers.is_empty() {
        println!("  callers (none direct)");
    } else {
        let shown: Vec<String> = callers.iter().take(12).map(|(n, p, l)| format!("{} ({}:{})", n, p, l)).collect();
        println!("  callers({}) {}", callers.len(), shown.join(", "));
        if callers.len() > 12 {
            println!("          … +{} more", callers.len() - 12);
        }
    }
    println!(
        "  impact  {} reach it (depth {}) · {}",
        impact.len(),
        impact.iter().map(|(_, d)| *d).max().unwrap_or(0),
        if covered { "covered by a test" } else { "NO covering test" }
    );
    0
}

type PithHit = (String, usize, String, Option<String>);

fn cap_join(names: &[&str], n: usize) -> String {
    if names.len() > n {
        format!("{}, … +{} more", names[..n].join(", "), names.len() - n)
    } else {
        names.join(", ")
    }
}

// ── dead / reachable (entry-point reachability) ─────────────────────────────

/// `dead` — functions defined but NOT reachable from any entry point (main, a callback
/// wired as a value, a test, or a `--root`). The transitive, entry-aware answer
/// `callers` can't give: a function with callers is still dead if all its callers are.
/// Source-level only — build conditions (`#[cfg]`, `#if`, `//go:build`) are FLAGGED on
/// each definition behind one, never evaluated, and the linker is not modelled; a
/// candidate list to pair with `--gc-sections`, not a proof.
pub fn run_dead(pairs: &Files, opts: &Opts) -> i32 {
    let g = query::build_graph(pairs);
    let (dead, reachable_n) = g.dead(&opts.roots);
    if opts.count {
        println!("{}", dead.len());
        return 0;
    }
    let guarded = dead.iter().filter(|(_, p, l)| g.guard(p, *l).is_some()).count();
    eprintln!(
        "pith dead: source-level unreachable from main/exports/callbacks/tests{} — {} reachable, {} dead{}. Build conditions are flagged, not evaluated; not linker-aware (pair with --gc-sections).",
        if opts.roots.is_empty() { String::new() } else { format!("/{}", opts.roots.join("/")) },
        reachable_n,
        dead.len(),
        if guarded > 0 { format!(" ({} behind #[cfg]/#if — maybe live in another build)", guarded) } else { String::new() }
    );
    if dead.is_empty() {
        println!("(none)");
        return 0;
    }
    let shown = dead.len().min(opts.budget);
    for (name, p, l) in dead.iter().take(shown) {
        let guard = g.guard(p, *l);
        if opts.json {
            match guard {
                Some(c) => println!(r#"{{"symbol":"{}","site":"{}:{}","guard":"{}"}}"#, name, p, l, c.replace('\\', "\\\\").replace('"', "\\\"")),
                None => println!(r#"{{"symbol":"{}","site":"{}:{}"}}"#, name, p, l),
            }
        } else {
            match guard {
                Some(c) => println!("{}:{}: {}  [behind `{}` — may be live in another build]", p, l, name, c),
                None => println!("{}:{}: {}", p, l, name),
            }
        }
    }
    if dead.len() > shown {
        println!("… +{} more (raise --budget)", dead.len() - shown);
    }
    0
}

/// `big` — the longest function definitions in the repo, ranked, each with how many
/// call sites reach it.
///
/// Answers "which code is long / where does complexity actually sit", which every agent
/// currently answers by hand-rolling an awk script over brace columns — a heuristic that
/// breaks on macros, K&R style and nested blocks. This is the AST's own extent, so it is
/// exact.
///
/// Length alone is not a verdict, which is why the caller count is on the same line: a
/// 200-line function nothing calls is dead weight, a 200-line function forty things call
/// is the blast radius of every change you make to it. The DECIDE line spells that out.
pub fn run_big(pairs: &Files, opts: &Opts) -> i32 {
    let mut defs = query::find_all_defs(pairs);
    if let Some(pf) = &opts.path_glob {
        defs.retain(|d| d.path.contains(pf.as_str()));
    }
    if opts.count {
        println!("{}", defs.len());
        return if defs.is_empty() { 1 } else { 0 };
    }
    if defs.is_empty() {
        eprintln!("pith big: no function definitions found");
        return 1;
    }
    let g = query::build_graph(pairs);
    let total: usize = defs.iter().map(|d| d.lines).sum();
    let median = defs[defs.len() / 2].lines;
    eprintln!(
        "pith big: {} functions, {} lines of bodies, median {} lines. Longest first.",
        defs.len(),
        total,
        median
    );
    let shown = defs.len().min(opts.budget.min(40));
    for d in defs.iter().take(shown) {
        let ncallers = g.callers(&d.name).len();
        if opts.json {
            println!(
                r#"{{"symbol":"{}","site":"{}:{}","lines":{},"callers":{}}}"#,
                d.name, d.path, d.line, d.lines, ncallers
            );
        } else {
            println!("{:>6}  {:>4} callers  {}:{}: {}", d.lines, ncallers, d.path, d.line, d.name);
        }
    }
    if defs.len() > shown {
        println!("… +{} more (raise --budget)", defs.len() - shown);
    }
    if !opts.json {
        let top = &defs[0];
        let tc = g.callers(&top.name).len();
        eprintln!("DECIDE:");
        eprintln!(
            "  • longest is {} ({} lines, {} callers) — {}",
            top.name,
            top.lines,
            tc,
            if tc == 0 {
                "nothing calls it: check `pith reachable` before spending effort on it"
            } else if tc >= 10 {
                "widely called: split it before changing it, the blast radius is real"
            } else {
                "few callers: safe to refactor, `pith show` it and start"
            }
        );
        eprintln!("  • long ≠ hot. Confirm it is on a hot path (`pith callers`, `pith impact`) before optimising.");
    }
    0
}

/// `reachable <fn>` — is the function reachable from an entry point? Exit 0 reachable,
/// 1 unreachable (source-level dead), 2 not defined.
pub fn run_reachable(pairs: &Files, name: &str, opts: &Opts) -> i32 {
    let g = query::build_graph(pairs);
    note_homonyms(&g, name, opts);
    if g.def_site(name).is_none() {
        eprintln!("pith reachable: '{}' is not defined", name);
        return 2;
    }
    if g.is_reachable(name, &opts.roots) {
        let why = if g.is_root(name) { " (itself a root: main/export/callback/test)" } else { "" };
        println!("REACHABLE  {} — reached from an entry point{}", name, why);
        0
    } else {
        println!("UNREACHABLE  {} — source-level dead: no path from main/exports/callbacks/tests", name);
        1
    }
}

// ── cochange (git co-change coupling) ───────────────────────────────────────

/// `cochange <file|symbol>` — files that historically change in the SAME commits as the
/// target, ranked by how often. Pure `git log` analysis: deterministic, explainable
/// ("18/42 commits"), no learned weights. Answers "if I touch this, what else usually
/// moves?" — the coupling that `callers`/`impact` (static) can't see (config, docs,
/// tests, sibling modules edited together by habit).
pub fn run_cochange(pairs: &Files, name: &str, opts: &Opts) -> i32 {
    // Resolve the target to a repo file: an explicit path, else the symbol's def site.
    let file = if std::path::Path::new(name).is_file() {
        name.to_string()
    } else {
        let locs = query::locate_symbol(pairs, name);
        match locs.iter().find(|d| !d.is_proto).or_else(|| locs.first()) {
            Some(l) => l.path.clone(),
            None => {
                eprintln!("pith cochange: '{}' is neither a file nor a defined symbol", name);
                return 1;
            }
        }
    };

    // Commits that touched the target (bounded — recent coupling is the signal).
    const MAX_COMMITS: usize = 500;
    let shas: Vec<String> = match Command::new("git")
        .args(["log", "--format=%H", &format!("--max-count={}", MAX_COMMITS), "--", &file])
        .output()
    {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).lines().map(|s| s.to_string()).collect(),
        _ => {
            eprintln!("pith cochange: no git history for {} (untracked or not a repo)", file);
            return 1;
        }
    };
    let total = shas.len();
    if total == 0 {
        eprintln!("pith cochange: no commits touch {}", file);
        return 1;
    }

    // For those commits, tally every OTHER file that changed alongside the target.
    let mut args: Vec<&str> = vec!["show", "--name-only", "--format=C:%H"];
    args.extend(shas.iter().map(|s| s.as_str()));
    let out = match Command::new("git").args(&args).output() {
        Ok(o) if o.status.success() => o.stdout,
        _ => {
            eprintln!("pith cochange: git show failed");
            return 1;
        }
    };
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for line in String::from_utf8_lossy(&out).lines() {
        if line.is_empty() || line.starts_with("C:") {
            continue; // commit boundary / blank
        }
        if line == file {
            continue; // the target itself
        }
        *counts.entry(line.to_string()).or_insert(0) += 1;
    }

    if opts.count {
        println!("{}", counts.len());
        return 0;
    }

    // Rank: most-coupled first, then by path for determinism.
    let mut ranked: Vec<(String, usize)> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    if ranked.is_empty() {
        eprintln!("pith cochange: {} only ever changed alone ({} commit(s))", file, total);
        return 0;
    }
    eprintln!("pith cochange: {} — {} commit(s) analysed; files that move with it:", file, total);
    let shown = ranked.len().min(opts.budget);
    for (path, n) in ranked.iter().take(shown) {
        let pct = n * 100 / total;
        if opts.json {
            println!(r#"{{"file":"{}","cochanges":{},"of":{},"pct":{}}}"#, path, n, total, pct);
        } else {
            println!("  {}/{}  {:>3}%  {}", n, total, pct, path);
        }
    }
    if ranked.len() > shown {
        println!("… +{} more (raise --budget)", ranked.len() - shown);
    }
    0
}

/// Top-N files most-coupled to `file`, as `path (pct%)` strings — for the magnus board.
/// Same git-derived signal as `run_cochange`, trimmed to a one-line summary.
pub fn coupled_files(file: &str, top: usize) -> Vec<String> {
    let shas: Vec<String> = match Command::new("git")
        .args(["log", "--format=%H", "--max-count=500", "--", file])
        .output()
    {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).lines().map(|s| s.to_string()).collect(),
        _ => return Vec::new(),
    };
    let total = shas.len();
    if total == 0 {
        return Vec::new();
    }
    let mut args: Vec<&str> = vec!["show", "--name-only", "--format=C:%H"];
    args.extend(shas.iter().map(|s| s.as_str()));
    let out = match Command::new("git").args(&args).output() {
        Ok(o) if o.status.success() => o.stdout,
        _ => return Vec::new(),
    };
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for line in String::from_utf8_lossy(&out).lines() {
        if line.is_empty() || line.starts_with("C:") || line == file {
            continue;
        }
        *counts.entry(line.to_string()).or_insert(0) += 1;
    }
    let mut ranked: Vec<(String, usize)> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked
        .into_iter()
        .take(top)
        .map(|(p, n)| {
            let short = p.rsplit('/').next().unwrap_or(&p).to_string();
            format!("{} ({}%)", short, n * 100 / total)
        })
        .collect()
}

// ── history ─────────────────────────────────────────────────────────────────

/// `history <symbol>` — the commits that changed the symbol's own lines (git log -L),
/// so an agent knows if a bug is new and who last touched it. Fuses with `impact`.
pub fn run_history(pairs: &Files, sym: &str, opts: &Opts) -> i32 {
    let locs = query::locate_symbol(pairs, sym);
    let loc = match locs.iter().find(|d| !d.is_proto).or_else(|| locs.first()) {
        Some(l) => l,
        None => {
            eprintln!("pith history: no definition of '{}' found", sym);
            return 1;
        }
    };
    let range = format!("{},{}:{}", loc.start_line, loc.end_line, loc.path);
    let out = Command::new("git")
        .args(["log", "-s", "-L", &range, "--format=%h|%ad|%s", "--date=short", &format!("--max-count={}", opts.budget)])
        .output();
    let printed = match out {
        Ok(o) if o.status.success() && !o.stdout.is_empty() => {
            println!("history of {} ({}:{}):", sym, loc.path, loc.start_line);
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                let mut it = line.splitn(3, '|');
                let (h, d, s) = (it.next().unwrap_or(""), it.next().unwrap_or(""), it.next().unwrap_or(""));
                if opts.json {
                    println!(r#"{{"commit":"{}","date":"{}","subject":"{}"}}"#, h, d, s.replace('"', "'"));
                } else {
                    println!("  {}  {}  {}", h, d, s);
                }
            }
            true
        }
        _ => false,
    };
    if !printed {
        // Fallback: whole-file history (line-precise -L unavailable, e.g. untracked).
        let out = Command::new("git")
            .args(["log", "--oneline", &format!("--max-count={}", opts.budget), "--", &loc.path])
            .output();
        match out {
            Ok(o) if o.status.success() && !o.stdout.is_empty() => {
                println!("history of {} (file {}, line-precise unavailable):", sym, loc.path);
                print!("{}", String::from_utf8_lossy(&o.stdout));
            }
            _ => {
                eprintln!("pith history: no git history for {} (untracked or not a repo)", loc.path);
                return 1;
            }
        }
    }
    0
}

// ── trace ────────────────────────────────────────────────────────────────────

/// One side of a file-path coupling.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Writer,
    Reader,
    Unknown,
}

/// `trace <path-substr>` — the writers vs readers of a file path, across repos. Two
/// binaries coupled by a cache file (compositor writes it, shell reads it via inotify) are
/// invisible to any single-repo call graph; this follows the LINK — the shared path string —
/// instead. Aliases (a `#define`/const holding the path) are resolved so the real open sites
/// are found, not just the literal. Each site is classified writer/reader by the I/O API in
/// its immediate neighbourhood; ambiguous sites are listed UNCLASSIFIED, never guessed.
///
/// `pairs` should already span every root (cwd + each `--root`); the caller merges them.
pub fn run_trace(pairs: &Files, needle: &str, opts: &Opts) -> i32 {
    // 1. Alias discovery: symbols whose string value carries the path. `#define CACHE "…"`
    //    or `const char *cache = "…"` — the open sites use the NAME, not the literal.
    let def_re = regex::Regex::new(r#"#\s*define\s+([A-Za-z_]\w*)\s+"([^"]*)""#).unwrap();
    let asn_re = regex::Regex::new(r#"([A-Za-z_]\w*)\s*(?:\[[^\]]*\])?\s*=\s*"([^"]*)""#).unwrap();
    let mut aliases: Vec<String> = Vec::new();
    for (_, src, _) in pairs {
        for re in [&def_re, &asn_re] {
            for c in re.captures_iter(src) {
                if c[2].contains(needle) && !aliases.contains(&c[1].to_string()) {
                    aliases.push(c[1].to_string());
                }
            }
        }
    }

    // 2. Every line that names the path or one of its aliases, classified by nearby I/O.
    let mut sites: Vec<(String, usize, String, Role)> = Vec::new();
    for (label, src, _) in pairs {
        let lines: Vec<&str> = src.lines().collect();
        for (i, raw) in lines.iter().enumerate() {
            let names_path = raw.contains(needle);
            let names_alias = aliases.iter().any(|a| contains_word(raw, a));
            if !names_path && !names_alias {
                continue;
            }
            // The alias/path DECLARATION (`#define X "…"`, `char *x = "…"`) is not itself
            // an access — skip it so it doesn't pollute the reader/writer split. An inline
            // `fopen("…path…", …)` has no `= "…"`, so it is (correctly) kept.
            let is_decl = def_re.is_match(raw)
                || asn_re.captures(raw).is_some_and(|c| c[2].contains(needle));
            if is_decl {
                continue;
            }
            let lo = i.saturating_sub(3);
            let hi = (i + 4).min(lines.len());
            let window = lines[lo..hi].join("\n");
            sites.push((label.clone(), i + 1, raw.trim().to_string(), classify(&window)));
        }
    }

    if sites.is_empty() {
        eprintln!("pith trace: no reference to '{}' (path or a #define/const holding it)", needle);
        return 1;
    }

    let of = |role: Role| sites.iter().filter(move |s| s.3 == role);
    if opts.json {
        for (label, line, text, role) in &sites {
            println!(
                r#"{{"role":"{}","at":"{}:{}","code":"{}"}}"#,
                role_tag(*role), label, line, text.replace('\\', "\\\\").replace('"', "\\\"")
            );
        }
        return 0;
    }

    if !aliases.is_empty() {
        println!("trace \"{}\"  (aliases: {})", needle, aliases.join(", "));
    } else {
        println!("trace \"{}\"", needle);
    }
    for (title, role) in [("WRITERS", Role::Writer), ("READERS", Role::Reader), ("UNCLASSIFIED", Role::Unknown)] {
        let group: Vec<_> = of(role).collect();
        if group.is_empty() {
            continue;
        }
        println!("{} ({})", title, group.len());
        for (label, line, text, _) in group.iter().take(opts.budget) {
            println!("  {}:{}  {}", label, line, text);
        }
        if group.len() > opts.budget {
            println!("  … +{} more (raise --budget)", group.len() - opts.budget);
        }
    }
    0
}

/// Does `line` contain `word` as a whole identifier (not a substring of a longer name)?
fn contains_word(line: &str, word: &str) -> bool {
    let b = line.as_bytes();
    let mut from = 0;
    while let Some(rel) = line[from..].find(word) {
        let s = from + rel;
        let e = s + word.len();
        let before = s == 0 || !is_ident_byte(b[s - 1]);
        let after = e == b.len() || !is_ident_byte(b[e]);
        if before && after {
            return true;
        }
        from = s + 1;
    }
    false
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Classify a small source window as a writer, reader, or (when the signals are mixed or
/// absent) unknown. Substring signals are chosen to be high-confidence I/O markers.
fn classify(window: &str) -> Role {
    const WRITE: &[&str] = &[
        "O_WRONLY", "O_CREAT", "O_TRUNC", "O_APPEND", "O_RDWR", "fprintf", "fwrite",
        "fputs", "fputc", "ftruncate", "mkstemp", "rename(", "write(", ",\"w\"",
        ", \"w\"", ",\"a\"", ", \"a\"", "\"w+\"", "\"wb\"", "\"ab\"",
    ];
    const READ: &[&str] = &[
        "O_RDONLY", "fscanf", "fread", "fgets", "getline", "inotify", "IN_MODIFY",
        "IN_CLOSE_WRITE", "read(", "stat(", "access(", ",\"r\"", ", \"r\"", "\"rb\"", "\"r+\"",
    ];
    let w = WRITE.iter().any(|s| window.contains(s));
    let r = READ.iter().any(|s| window.contains(s));
    match (w, r) {
        (true, false) => Role::Writer,
        (false, true) => Role::Reader,
        _ => Role::Unknown, // both (ambiguous) or neither (no I/O nearby)
    }
}

fn role_tag(r: Role) -> &'static str {
    match r {
        Role::Writer => "writer",
        Role::Reader => "reader",
        Role::Unknown => "unknown",
    }
}

// ── expand ───────────────────────────────────────────────────────────────────

/// `expand <macro|expr>` — resolve C/C++ object-like `#define`s transitively and
/// evaluate the integer arithmetic, so `TH_BAR_H + TH_GAP*2` prints its final number
/// instead of leaving the layout math to the reader. Only object-like integer macros are
/// followed; function-like macros, floats, and unknown identifiers are REPORTED (exit 1),
/// never silently mis-evaluated.
pub fn run_expand(pairs: &Files, expr: &str, opts: &Opts) -> i32 {
    let macros = collect_defines(pairs);
    let toks = match tokenize(expr) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("pith expand: {}", e);
            return 2;
        }
    };
    let mut visiting = HashSet::new();
    let expanded = match expand_tokens(&toks, &macros, 0, &mut visiting) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("pith expand: {}", e);
            return 1;
        }
    };
    match eval(&expanded) {
        Ok(v) => {
            let sub = render(&expanded);
            let src = expr.trim();
            if opts.json {
                println!(
                    r#"{{"expr":"{}","expanded":"{}","value":{},"hex":"0x{:x}"}}"#,
                    src.replace('"', "'"), sub.replace('"', "'"), v, v
                );
            } else if sub != src {
                println!("{} = {} = {}  (0x{:x})", src, sub, v, v);
            } else {
                println!("{} = {}  (0x{:x})", src, v, v);
            }
            0
        }
        Err(e) => {
            eprintln!("pith expand: {}", e);
            1
        }
    }
}

/// Every object-like `#define NAME body` across the C/C++ sources, `NAME → body`. A
/// function-like macro (`NAME(args)` with the paren flush against the name) is skipped —
/// this evaluator only follows integer constants. First definition wins on a redefinition.
fn collect_defines(pairs: &Files) -> HashMap<String, String> {
    let re = regex::Regex::new(
        r"(?m)^[ \t]*#[ \t]*define[ \t]+([A-Za-z_]\w*)(\([^)]*\))?[ \t]*(.*)$",
    )
    .unwrap();
    let mut m = HashMap::new();
    for (_, src, lang) in pairs {
        if !matches!(lang, Lang::C | Lang::Cpp) {
            continue;
        }
        let joined = join_continuations(src);
        for c in re.captures_iter(&joined) {
            if c.get(2).is_some() {
                continue; // function-like macro (`FOO(x)`) — not a constant
            }
            let val = strip_comment(c[3].trim()).trim().to_string();
            if val.is_empty() {
                continue; // bare `#define GUARD` — no value to evaluate
            }
            m.entry(c[1].to_string()).or_insert(val);
        }
    }
    m
}

/// Splice `\`-continued preprocessor lines back into one logical line.
fn join_continuations(src: &str) -> String {
    src.replace("\\\r\n", " ").replace("\\\n", " ")
}

/// Drop a trailing `// …` or `/* … */` comment from a macro body.
fn strip_comment(s: &str) -> String {
    let cut = |s: &str| -> usize {
        let a = s.find("//").unwrap_or(s.len());
        let b = s.find("/*").unwrap_or(s.len());
        a.min(b)
    };
    s[..cut(s)].to_string()
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(i64),
    Id(String),
    Op(String), // + - * / % & | ^ ~ << >>
    LP,
    RP,
}

/// Lex an integer expression: decimal/hex(`0x`)/octal(`0…`)/binary(`0b`) literals with
/// U/L suffixes stripped, identifiers, parens, and the C integer operators. A stray char
/// (a float `.`, a string, `?:`) is a hard error — better than a wrong number.
fn tokenize(s: &str) -> Result<Vec<Tok>, String> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i] as char;
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() {
            let start = i;
            while i < b.len() && {
                let d = b[i] as char;
                d.is_ascii_alphanumeric() || d == 'x' || d == 'X'
            } {
                i += 1;
            }
            let lit = &s[start..i];
            out.push(Tok::Num(parse_int(lit)?));
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < b.len() && {
                let d = b[i] as char;
                d.is_ascii_alphanumeric() || d == '_'
            } {
                i += 1;
            }
            out.push(Tok::Id(s[start..i].to_string()));
        } else if c == '(' {
            out.push(Tok::LP);
            i += 1;
        } else if c == ')' {
            out.push(Tok::RP);
            i += 1;
        } else if c == '<' && b.get(i + 1) == Some(&b'<') {
            out.push(Tok::Op("<<".into()));
            i += 2;
        } else if c == '>' && b.get(i + 1) == Some(&b'>') {
            out.push(Tok::Op(">>".into()));
            i += 2;
        } else if "+-*/%&|^~".contains(c) {
            out.push(Tok::Op(c.to_string()));
            i += 1;
        } else {
            return Err(format!("cannot evaluate: unexpected '{}' in \"{}\"", c, s));
        }
    }
    Ok(out)
}

/// Parse a C integer literal (any base, with an optional `u`/`l` suffix).
fn parse_int(lit: &str) -> Result<i64, String> {
    let t = lit.trim_end_matches(['u', 'U', 'l', 'L']);
    let r = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16)
    } else if let Some(bin) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        i64::from_str_radix(bin, 2)
    } else if t.len() > 1 && t.starts_with('0') {
        i64::from_str_radix(&t[1..], 8)
    } else {
        t.parse::<i64>()
    };
    r.map_err(|_| format!("not an integer literal: '{}'", lit))
}

/// Replace each identifier that names an object-like macro with its (recursively expanded)
/// body. A cycle (`#define A A`) or depth blow-up stops with an error; an identifier that
/// is not a known macro is left in place — `eval` then reports it as unresolved.
fn expand_tokens(
    toks: &[Tok],
    macros: &HashMap<String, String>,
    depth: usize,
    visiting: &mut HashSet<String>,
) -> Result<Vec<Tok>, String> {
    if depth > 100 {
        return Err("macro expansion too deep (recursive #define?)".into());
    }
    let mut out = Vec::new();
    for t in toks {
        match t {
            Tok::Id(name) if macros.contains_key(name) => {
                if visiting.contains(name) {
                    return Err(format!("recursive macro '{}'", name));
                }
                visiting.insert(name.clone());
                let body = tokenize(&macros[name])?;
                let expanded = expand_tokens(&body, macros, depth + 1, visiting)?;
                visiting.remove(name);
                // Wrap a multi-token body in parens so operator precedence at the use site
                // matches the C preprocessor's textual substitution — unless the body is
                // already fully parenthesized (avoids ugly `((…))`).
                if expanded.len() > 1 && !already_wrapped(&expanded) {
                    out.push(Tok::LP);
                    out.extend(expanded);
                    out.push(Tok::RP);
                } else {
                    out.extend(expanded);
                }
            }
            other => out.push(other.clone()),
        }
    }
    Ok(out)
}

/// True when the token stream is `( … )` with the opening paren matching the final one —
/// i.e. an extra wrap would be redundant.
fn already_wrapped(toks: &[Tok]) -> bool {
    if toks.first() != Some(&Tok::LP) || toks.last() != Some(&Tok::RP) {
        return false;
    }
    let mut depth = 0;
    for (k, t) in toks.iter().enumerate() {
        match t {
            Tok::LP => depth += 1,
            Tok::RP => depth -= 1,
            _ => {}
        }
        // If depth hits 0 before the last token, the first `(` closed early.
        if depth == 0 && k + 1 < toks.len() {
            return false;
        }
    }
    true
}

/// Left/right binding power of a binary operator (C precedence, low → high).
fn binding(op: &str) -> (u8, u8) {
    match op {
        "|" => (1, 2),
        "^" => (3, 4),
        "&" => (5, 6),
        "<<" | ">>" => (7, 8),
        "+" | "-" => (9, 10),
        "*" | "/" | "%" => (11, 12),
        _ => (0, 0),
    }
}

/// Evaluate a fully-expanded token stream to an `i64`.
fn eval(toks: &[Tok]) -> Result<i64, String> {
    let mut p = Parser { t: toks, i: 0 };
    let v = p.expr(0)?;
    if p.i != toks.len() {
        return Err(format!("trailing tokens after expression: {}", render(&toks[p.i..])));
    }
    Ok(v)
}

struct Parser<'a> {
    t: &'a [Tok],
    i: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }

    fn expr(&mut self, min_bp: u8) -> Result<i64, String> {
        let mut lhs = self.unary()?;
        while let Some(Tok::Op(op)) = self.peek() {
            let (lbp, rbp) = binding(op);
            if lbp == 0 || lbp < min_bp {
                break;
            }
            let op = op.clone();
            self.i += 1;
            let rhs = self.expr(rbp)?;
            lhs = apply(&op, lhs, rhs)?;
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<i64, String> {
        match self.peek() {
            Some(Tok::Op(op)) if op == "-" || op == "~" || op == "+" => {
                let op = op.clone();
                self.i += 1;
                let v = self.unary()?;
                Ok(match op.as_str() {
                    "-" => v.wrapping_neg(),
                    "~" => !v,
                    _ => v,
                })
            }
            _ => self.primary(),
        }
    }

    fn primary(&mut self) -> Result<i64, String> {
        match self.peek() {
            Some(Tok::Num(n)) => {
                let n = *n;
                self.i += 1;
                Ok(n)
            }
            Some(Tok::LP) => {
                self.i += 1;
                let v = self.expr(0)?;
                match self.peek() {
                    Some(Tok::RP) => {
                        self.i += 1;
                        Ok(v)
                    }
                    _ => Err("unbalanced parentheses".into()),
                }
            }
            Some(Tok::Id(name)) => Err(format!("unresolved identifier '{}' (not an integer #define)", name)),
            Some(t) => Err(format!("unexpected token {}", render(std::slice::from_ref(t)))),
            None => Err("unexpected end of expression".into()),
        }
    }
}

fn apply(op: &str, a: i64, b: i64) -> Result<i64, String> {
    Ok(match op {
        "+" => a.wrapping_add(b),
        "-" => a.wrapping_sub(b),
        "*" => a.wrapping_mul(b),
        "/" => {
            if b == 0 {
                return Err("division by zero".into());
            }
            a.wrapping_div(b)
        }
        "%" => {
            if b == 0 {
                return Err("modulo by zero".into());
            }
            a.wrapping_rem(b)
        }
        "<<" => a.wrapping_shl(b as u32),
        ">>" => a.wrapping_shr(b as u32),
        "&" => a & b,
        "|" => a | b,
        "^" => a ^ b,
        _ => return Err(format!("unknown operator '{}'", op)),
    })
}

/// Render a token stream back to a readable expression (for showing the substitution).
fn render(toks: &[Tok]) -> String {
    let mut s = String::new();
    for (k, t) in toks.iter().enumerate() {
        let piece = match t {
            Tok::Num(n) => n.to_string(),
            Tok::Id(x) => x.clone(),
            Tok::Op(o) => o.clone(),
            Tok::LP => "(".into(),
            Tok::RP => ")".into(),
        };
        if k > 0 && !matches!(t, Tok::RP) && !matches!(toks[k - 1], Tok::LP) {
            s.push(' ');
        }
        s.push_str(&piece);
    }
    s
}
