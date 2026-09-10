//! `changed` and `tests` — the two questions an agent asks about its OWN work.
//!
//! A diff is a set of line ranges; every other pith verb speaks in symbols. `changed`
//! is the join: it takes the hunks git reports and names the functions they land in,
//! each with the blast radius and test coverage that decide whether the change is safe.
//! `tests` is the follow-up — not "is it covered" but "by WHICH test", which is the
//! only form of the answer you can actually run.

use crate::lang::Lang;
use crate::model::Opts;
use crate::query;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

type Files = [(String, String, Lang)];

/// What a diff did, in the two shapes that matter to a symbol-level report: the new-side
/// line ranges of every file that still exists, and the paths of the ones that do not.
type Diff = (BTreeMap<String, Vec<(usize, usize)>>, Vec<String>);

/// New-side line ranges per file, from `git diff -U0`. Untracked files are folded in
/// whole, because "not in git yet" is the most common shape of a new file an agent
/// just wrote and the one a plain `git diff` silently omits.
fn changed_ranges(gitref: &str) -> Option<Diff> {
    let out = Command::new("git").args(["diff", "-U0", gitref, "--"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let mut map: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    let mut gone: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut minus = String::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if let Some(rest) = line.strip_prefix("--- ") {
            minus = rest.strip_prefix("a/").unwrap_or("").to_string();
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            // `+++ /dev/null` is a DELETED file. Leaving `cur` pointing at the previous
            // one credited its deletion hunk to a file that never changed.
            cur = rest.strip_prefix("b/").unwrap_or("").to_string();
            // A file whose new side is /dev/null was deleted. Its symbols are gone, so it
            // has no hunks worth mapping — but "I deleted this" is exactly the kind of
            // thing a review of your own change must not silently omit.
            if cur.is_empty() && !minus.is_empty() {
                gone.push(minus.clone());
            }
        } else if line.starts_with("@@") {
            // @@ -a,b +c,d @@  — only the new side matters; d may be absent (means 1)
            // and may be 0 (a pure deletion, recorded as the line it happened at).
            if let Some(plus) = line.split_whitespace().find(|w| w.starts_with('+')) {
                let spec = &plus[1..];
                let (a, n) = match spec.split_once(',') {
                    Some((a, n)) => (a.parse::<usize>().ok(), n.parse::<usize>().ok()),
                    None => (spec.parse::<usize>().ok(), Some(1)),
                };
                if let (Some(a), Some(n)) = (a, n) {
                    if !cur.is_empty() {
                        map.entry(cur.clone()).or_default().push((a.max(1), (a + n.max(1)).saturating_sub(1)));
                    }
                }
            }
        }
    }
    if let Ok(u) = Command::new("git").args(["ls-files", "--others", "--exclude-standard"]).output() {
        for f in String::from_utf8_lossy(&u.stdout).lines() {
            if !f.is_empty() && Path::new(f).is_file() {
                map.entry(f.to_string()).or_default().push((1, usize::MAX));
            }
        }
    }
    Some((map, gone))
}

/// `changed [--since <ref>]` — which SYMBOLS this change touches, not which lines.
///
/// Defaults to `HEAD`, i.e. everything uncommitted. Each touched symbol carries the two
/// facts that decide whether it is safe to ship: how many functions reach it, and
/// whether any test does.
pub fn run_changed(pairs: &Files, opts: &Opts) -> i32 {
    let gitref = opts.since.as_deref().unwrap_or("HEAD");
    let (ranges, gone) = match changed_ranges(gitref) {
        Some((r, g)) if !r.is_empty() || !g.is_empty() => (r, g),
        Some(_) => {
            eprintln!("pith changed: nothing changed since {}", gitref);
            return 1;
        }
        None => {
            eprintln!("pith changed: git diff against '{}' failed (not a repo, or unknown ref)", gitref);
            return 2;
        }
    };

    // `--path` on this verb means "report only this part of my change" — it must not
    // also shrink the graph, or the blast radius comes back as 0 for a symbol the whole
    // project calls. The report is filtered; the reach is measured against everything.
    let whole_tree;
    let graph_pairs: &Files = match opts.path_glob {
        Some(_) => {
            let wide = Opts { path_glob: None, ..Opts::default() };
            whole_tree = crate::walk::collect_pairs(&crate::walk::root(opts), &wide);
            &whole_tree
        }
        None => pairs,
    };

    // name → (path, first line, last line, brand-new file?)
    let mut touched: BTreeMap<String, (String, usize, usize, bool)> = BTreeMap::new();
    let mut plain: Vec<(String, usize)> = Vec::new(); // files pith does not parse
    for (file, hunks) in &ranges {
        if let Some(g) = &opts.path_glob {
            if !file.contains(g.as_str()) {
                continue;
            }
        }
        let lang = match Lang::from_path(Path::new(file)) {
            Some(l) => l,
            None => {
                plain.push((file.clone(), hunks.len()));
                continue;
            }
        };
        let src = match std::fs::read(file) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(_) => continue, // deleted by the change; its symbols are gone with it
        };
        let defs = query::file_defs(&src, lang);
        let whole = hunks.iter().any(|(_, e)| *e == usize::MAX);
        for d in defs.iter().filter(|d| !d.is_proto) {
            if whole || hunks.iter().any(|(a, b)| *a <= d.end_line && d.line <= *b) {
                touched.insert(d.name.clone(), (file.clone(), d.line, d.end_line, whole));
            }
        }
    }

    if touched.is_empty() && plain.is_empty() && gone.is_empty() {
        eprintln!("pith changed: {} file(s) changed since {}, but no definition's lines were touched", ranges.len(), gitref);
        return 1;
    }
    if opts.count {
        println!("{}", touched.len());
        return 0;
    }

    // One graph for the whole report: blast radius and coverage are per-symbol answers,
    // but they come from one shared traversal, so N symbols cost one build.
    let g = query::build_graph(graph_pairs);
    if !opts.json {
        println!(
            "changed since {} — {} file(s), {} symbol(s) touched",
            gitref,
            ranges.len(),
            touched.len()
        );
    }
    for (name, (path, from, to, is_new)) in touched.iter().take(opts.budget) {
        let (callers, covered) = g.impact(name);
        if opts.json {
            println!(
                r#"{{"name":"{}","path":"{}","from":{},"to":{},"new_file":{},"reached_by":{},"tested":{}}}"#,
                name, path, from, to, is_new, callers.len(), covered
            );
        } else {
            println!(
                "  {:<28} {}:{}-{}  {} reach it · {}",
                name,
                path,
                from,
                to,
                callers.len(),
                if covered { "covered by a test" } else { "NO covering test" }
            );
        }
    }
    if touched.len() > opts.budget {
        println!("… +{} more symbol(s) (raise --budget)", touched.len() - opts.budget);
    }
    if !plain.is_empty() && !opts.json {
        println!("  (also changed, not parsed by pith: {})", plain.iter().map(|(f, _)| f.as_str()).collect::<Vec<_>>().join(", "));
    }
    if !gone.is_empty() && !opts.json {
        println!("  (deleted: {})", gone.join(", "));
    }
    0
}

/// `tests <sym>` — WHICH tests exercise this symbol, not merely whether one does.
///
/// `impact` already knows the answer is yes or no; a name you can pass to `cargo test`
/// / `pytest -k` is what actually lets the change be verified before it ships.
pub fn run_tests(pairs: &Files, sym: &str, opts: &Opts) -> i32 {
    let g = query::build_graph(pairs);
    crate::verbs::note_homonyms(&g, sym, opts);
    if g.def_site(sym).is_none() {
        eprintln!("pith tests: no definition of '{}' — check the name with `pith symbols {}`", sym, sym);
        return 2;
    }
    let (callers, _) = g.impact(sym);
    let mut found: Vec<(String, usize, String, usize)> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    // The symbol itself may be a test; a test that IS the symbol still covers it.
    // `impact` hands back node keys, so each `run` here is the one that really reaches
    // the symbol — asking `is_test` about the bare name would call every `run` in the
    // repo a test as soon as one of them lived in a test file.
    for (key, depth) in std::iter::once((sym.to_string(), 0usize)).chain(callers) {
        if !g.is_test(&key) || !seen.insert(key.clone()) {
            continue;
        }
        if let Some((p, l)) = g.def_site(&key) {
            found.push((query::name_of(&key).to_string(), depth, p.clone(), *l));
        }
    }
    if found.is_empty() {
        eprintln!(
            "pith tests: NO test reaches {} ({} function(s) do) — it is untested",
            sym,
            callers_len(&g, sym)
        );
        return 1;
    }
    found.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    if opts.count {
        println!("{}", found.len());
        return 0;
    }
    if !opts.json {
        println!("{} test(s) reach {}:", found.len(), sym);
    }
    for (name, depth, p, l) in found.iter().take(opts.budget) {
        if opts.json {
            println!(r#"{{"test":"{}","depth":{},"at":"{}:{}"}}"#, name, depth, p, l);
        } else {
            println!("  {:<40} {}:{}  ({} hop(s) away)", name, p, l, depth);
        }
    }
    if found.len() > opts.budget {
        println!("… +{} more (raise --budget)", found.len() - opts.budget);
    }
    0
}

fn callers_len(g: &query::Graph, sym: &str) -> usize {
    g.impact(sym).0.len()
}
