//! The only impure layer: gather the code + runtime facts, in-process. magnus links
//! pith and rind as libraries, so a magnus call is ONE repo walk + ONE cached call
//! graph — not six pith subprocesses each re-walking and re-parsing the tree. The
//! board/hint logic downstream stays a pure function of `Facts` (testable offline).

use crate::Facts;
use pith::model::Opts;
use pith::query::{self, Cmd};
use pith::{verbs, walk};
use rayon::prelude::*;
use rind::probe::State;
use std::path::Path;
use std::process::Command;

pub fn gather(name: &str, with_runtime: bool) -> Facts {
    let mut f = Facts { name: name.to_string(), ..Default::default() };

    // Runtime probe runs concurrently — it's an independent shell-out (systemctl/proc),
    // so it overlaps the code work for free.
    let rt = if with_runtime {
        let n = name.to_string();
        Some(std::thread::spawn(move || rind::probe::gather(&n, 0)))
    } else {
        None
    };

    let opts = Opts::default();
    // ONE walk + read of the tree; every code fact below is derived from this.
    let pairs = walk::collect_pairs(Path::new("."), &opts);

    // ONE call-graph build (content-hash cached, parallel) — the expensive pass, shared
    // by callees/callers/blast/reachable instead of being redone per subprocess.
    let g = query::build_graph(&pairs);

    // Literal text occurrences (config keys, comments, filenames) — the false-negative
    // backstop's cheap half. Counts lines containing the token, matching `pith grep
    // --count`. No parse: a plain substring scan over the already-read sources.
    f.grep_hits = pairs.iter().map(|(_, src, _)| src.lines().filter(|l| l.contains(name)).count()).sum();

    let present = present_langs(&pairs);
    if let Some((def_path, def_line)) = g.def_site(name).cloned() {
        // A callable function/method: callers/blast/reachable/dead all apply.
        f.in_code = true;
        f.exact_sym = true;
        f.sym_kind = "function".into();
        f.calls = g.callees(name).into_iter().map(|(n, _, _)| n).collect();
        f.callers = g.callers(name).into_iter().map(|(n, p, l)| format!("{} ({}:{})", n, p, l)).collect();
        let (impact, covered) = g.impact(name);
        f.blast = impact.len();
        f.depth = impact.iter().map(|(_, d)| *d).max().unwrap_or(0);
        f.tested = covered;
        f.reachable = Some(g.is_reachable(name, &opts.roots));

        // Homonym count: how many distinct definitions share this name across the tree.
        // The graph is name-resolved (not scope-resolved), so when >1 exists the CALLERS /
        // CALLS / BLAST above are a UNION over all of them — surface it so the agent
        // disambiguates rather than trusting a merged board.
        let all_defs = query::locate_symbol(&pairs, name);
        let mut sites: Vec<(String, usize)> = all_defs.iter().filter(|d| !d.is_proto).map(|d| (d.path.clone(), d.start_line)).collect();
        sites.sort();
        sites.dedup();
        f.homonyms = sites.len();

        // Signature + doc, exactly as `pith brief` chooses it: scan the (gated) files,
        // prefer a real-definition hit, but keep scanning until one carries a doc-comment
        // — so a doc that lives on the header prototype (not the .c definition) is shown.
        // The site reported is that sig hit's site, falling back to the graph def site.
        let sig_prep = query::prepare_for(Cmd::Sig(name.to_string()), &present);
        let mut sig_hit: Option<(String, usize, String, Option<String>)> = None;
        for (label, src, lang) in &pairs {
            for h in query::search_file(label, src, *lang, &sig_prep, &opts) {
                let take = (h.path.clone(), h.line, h.text.clone(), h.extra.clone());
                if h.rank == 0 {
                    sig_hit = Some(take);
                    break;
                }
                sig_hit.get_or_insert(take);
            }
            if sig_hit.as_ref().map(|s| s.3.is_some()).unwrap_or(false) {
                break;
            }
        }
        f.site = sig_hit.as_ref().map(|s| format!("{}:{}", s.0, s.1)).unwrap_or_else(|| format!("{}:{}", def_path, def_line));
        if let Some((_, _, text, doc)) = &sig_hit {
            f.sig = text.clone();
            if let Some(d) = doc {
                f.doc = d.trim().trim_start_matches("/*").trim().to_string();
            }
        }

        // Callback wiring: sites where the name is used AS A VALUE (function pointer /
        // ops-table entry) — the indirect callers `callers` can't see. One parallel pass.
        let dprep = query::prepare_for(Cmd::Dispatch(name.to_string()), &present);
        f.dispatch_sites = pairs.par_iter().map(|(l, s, lang)| query::search_file(l, s, *lang, &dprep, &opts).len()).sum();

        // Last change: locate the symbol in its ONE defining file (for the exact line
        // range) and git-log -L that range — no whole-tree re-parse.
        if let Some(pair) = pairs.iter().find(|(l, _, _)| *l == def_path) {
            let locs = query::locate_symbol(std::slice::from_ref(pair), name);
            if let Some(loc) = locs.iter().find(|d| !d.is_proto).or_else(|| locs.first()) {
                f.last_change = last_change(&loc.path, loc.start_line, loc.end_line);
            }
        }
        // Habitual coupling: the top files that move in the same commits as this one — the
        // "if I touch this, what else usually moves?" signal static analysis can't give.
        f.coupled = verbs::coupled_files(&def_path, 3);
    } else {
        // Not a callable function. The broad-symbol backstop (struct fields, enum
        // constants, macros, near-misses) is the ONLY case that needs the uncached
        // symbol scan — so it runs only here, not on every function lookup. One pass:
        // exact-name matches set the real symbol; the rest become near-miss suggestions.
        for s in query::find_symbols(&pairs, name, false) {
            if s.name == name {
                if !f.exact_sym {
                    f.exact_sym = true;
                    f.sym_kind = verbs::friendly(&s.kind).to_string();
                    f.site = format!("{}:{}", s.path, s.line);
                }
            } else if !f.related.contains(&s.name) {
                f.related.push(s.name);
            }
        }
    }

    if let Some(t) = rt {
        if let Ok(r) = t.join() {
            f.runtime_state = r.state.tag().to_string();
            f.runtime_reason = r.reason.clone();
            f.runtime_found = r.state != State::NotFound;
            if f.runtime_found {
                f.runtime_linked = repo_declares(name);
            }
        }
    }
    f
}

/// Distinct languages present in the file set (so a query is compiled only for the
/// grammars that can actually match — skips the TS/PHP compile on a pure-C repo).
fn present_langs(pairs: &[(String, String, pith::lang::Lang)]) -> Vec<pith::lang::Lang> {
    let mut v: Vec<_> = pairs.iter().map(|(_, _, l)| *l).collect();
    v.sort_by_key(|l| *l as u8);
    v.dedup();
    v
}

/// The most recent commit that touched a symbol's own lines: `git log -L a,b:path`,
/// top entry only. Empty string if untracked / not a repo (the board just omits it).
fn last_change(path: &str, start: usize, end: usize) -> String {
    let range = format!("{},{}:{}", start, end, path);
    // Two-space field separator to match `pith history`'s rendering (`  {h}  {d}  {s}`),
    // so the CHANGED line — and its 80-char truncation — is identical to before.
    let out = Command::new("git")
        .args(["log", "-s", "-L", &range, "--format=%h  %ad  %s", "--date=short", "--max-count=1"])
        .output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").trim().to_string(),
        _ => String::new(),
    }
}

/// Proof-of-link for a runtime match: does THIS repo (cwd tree) actually build or ship a
/// binary / systemd unit of this name? Scans build files (`meson.build`, `CMakeLists.txt`,
/// `Cargo.toml`) and `*.service` units. Bounded walk — deterministic, no network, sub-ms.
/// Without this proof, a systemd unit sharing a name with a code symbol is a homonym.
fn repo_declares(name: &str) -> bool {
    fn build_declares(txt: &str, name: &str) -> bool {
        let pats = [
            format!("executable('{}'", name),
            format!("executable(\"{}\"", name),
            format!("add_executable({}", name),
            format!("add_executable( {}", name),
            format!("name = \"{}\"", name),
            format!("name=\"{}\"", name),
        ];
        if pats.iter().any(|p| txt.contains(p.as_str())) {
            return true;
        }
        for l in txt.lines() {
            if let Some(v) = l.trim().strip_prefix("ExecStart=") {
                let bin = v.split_whitespace().next().unwrap_or("");
                let base = bin.rsplit('/').next().unwrap_or(bin);
                if base == name {
                    return true;
                }
            }
        }
        false
    }
    fn walk(dir: &std::path::Path, name: &str, unit: &str, depth: usize, budget: &mut usize) -> bool {
        if depth > 6 || *budget == 0 {
            return false;
        }
        let rd = match std::fs::read_dir(dir) {
            Ok(r) => r,
            Err(_) => return false,
        };
        for e in rd.flatten() {
            if *budget == 0 {
                break;
            }
            let p = e.path();
            let fname = e.file_name();
            let fname = fname.to_string_lossy();
            if p.is_dir() {
                if matches!(fname.as_ref(), ".git" | "target" | "node_modules" | "build" | ".cache" | "dist") {
                    continue;
                }
                if walk(&p, name, unit, depth + 1, budget) {
                    return true;
                }
            } else {
                *budget -= 1;
                if fname == unit {
                    return true;
                }
                if matches!(fname.as_ref(), "meson.build" | "CMakeLists.txt" | "Cargo.toml") || fname.ends_with(".service") {
                    if let Ok(txt) = std::fs::read_to_string(&p) {
                        if build_declares(&txt, name) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
    let unit = format!("{}.service", name);
    let mut budget = 4000usize;
    walk(std::path::Path::new("."), name, &unit, 0, &mut budget)
}
