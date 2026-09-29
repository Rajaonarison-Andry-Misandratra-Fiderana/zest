//! `grove map` — the orientation board: what IS this codebase, in one call.
//!
//! Every section is RANKED and CAPPED. That is the whole design: an agent that wanted a
//! dump could already `cat` the tree, and a dump costs more context than the grep loop
//! it was meant to replace. What an agent cannot get cheaply is the ordering — which
//! modules depend on which, which functions everything reaches through, and which of
//! those are big, hot and untested at the same time. That last intersection is `RISK`,
//! the only section that says what to DO.

use pith::model::Opts;
use pith::query::{self, Graph};
use std::collections::{HashMap, HashSet};

use crate::{cap, module_of};

type Files = Vec<(String, String, pith::lang::Lang)>;

/// How many commits back `CHURN` looks. Deep enough to see a habit, shallow enough to
/// stay one fast git call.
const CHURN_DEPTH: usize = 200;

/// A module and what it calls into.
struct ModuleEdge {
    from: String,
    to: String,
    weight: usize,
}

pub fn run(pairs: &Files, opts: &Opts) -> i32 {
    if pairs.is_empty() {
        eprintln!("grove map: no source files found here (looked for C, C++, Rust, JS, TS/TSX, PHP)");
        return 1;
    }
    let g = query::build_graph(pairs);
    let defs = query::find_all_defs(pairs);

    let shape = shape_of(pairs);
    let attrib = Attribution::build(pairs, &g, &defs);
    let (modules, hidden_edges) = module_edges(&g, &attrib, &defs);
    let cycles = cycles_in(&modules);
    let core = core_symbols(&g, &attrib, opts.budget.min(10));
    let ambiguous = attrib.ambiguous_names(&defs);
    let heavy = heavy_symbols(&defs, &g, &attrib, opts.budget.min(8));
    let churn = churn_files(CHURN_DEPTH, opts.budget.min(6));
    let risk = risk_symbols(&defs, &g, opts.budget.min(6));
    let (dead, _total) = g.dead(&[]);
    let project = crate::project::detect();

    if opts.json {
        emit_json(&g, &shape, &project, &modules, hidden_edges, &cycles, &core, &heavy, &churn, &risk, &dead);
        return 0;
    }
    emit_text(&g, &shape, &project, &modules, hidden_edges, ambiguous, &cycles, &core, &heavy, &churn, &risk, &dead);
    0
}

// ── SHAPE ───────────────────────────────────────────────────────────────────

/// (total files, total lines, per-module (files, lines), languages present).
struct Shape {
    files: usize,
    lines: usize,
    per_module: Vec<(String, usize, usize)>, // module, files, lines — biggest first
    langs: Vec<String>,
}

fn shape_of(pairs: &Files) -> Shape {
    let mut per: HashMap<&str, (usize, usize)> = HashMap::new();
    let mut langs: HashSet<&str> = HashSet::new();
    let mut lines = 0;
    for (path, src, lang) in pairs {
        let n = src.lines().count();
        lines += n;
        let e = per.entry(module_of(path)).or_insert((0, 0));
        e.0 += 1;
        e.1 += n;
        langs.insert(lang_name(*lang));
    }
    let mut per_module: Vec<(String, usize, usize)> =
        per.into_iter().map(|(m, (f, l))| (m.to_string(), f, l)).collect();
    // Biggest module first; name as the tie-break so the board is reproducible.
    per_module.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    let mut langs: Vec<String> = langs.into_iter().map(|s| s.to_string()).collect();
    langs.sort();
    Shape { files: pairs.len(), lines, per_module, langs }
}

fn lang_name(l: pith::lang::Lang) -> &'static str {
    use pith::lang::Lang::*;
    match l {
        C => "C",
        Cpp => "C++",
        Rust => "Rust",
        Js => "JS",
        Ts => "TS",
        Tsx => "TSX",
        Php => "PHP",
        Py => "Python",
        Go => "Go",
        Java => "Java",
        Ruby => "Ruby",
        Cs => "C#",
        Kt => "Kotlin",
    }
}

// ── attribution: which call edges are trustworthy at repo scale ─────────────

/// pith's call graph resolves callees BY NAME — it has no scope or type information, by
/// design (no index, no build). At the scale of one symbol that is fine and the caller
/// disambiguates. At the scale of a whole repo it is not: `Vec::new()` and `Hit::new()`
/// collapse onto the same node, so a raw ranking puts `new`, `ok` and `collect` at the
/// top and a raw module graph grows edges between crates that never call each other.
///
/// So grove only aggregates edges it can ATTRIBUTE, on two deterministic tests:
///   1. exactly ONE definition of that name exists in the tree — otherwise the edge
///      could belong to any of the homonyms;
///   2. most of its call sites are not RECEIVER-QUALIFIED — nothing like `x.name(`,
///      `p->name(` or `Type::name(` in front of it — so it is a call to a free function
///      of this project rather than a method or associated function of the standard
///      library that merely shares the name.
///
/// A module path (`query::build_graph`) is NOT receiver-qualification: it names the same
/// free function the graph resolved. The two are told apart by case, the convention every
/// supported language follows — `Vec::new` is a type, `query::build_graph` is a module.
///
/// Both are read off the source, so a filtered-out symbol can be checked by eye. The
/// cost is that method-heavy codebases (JS, PHP) show a thinner board; the alternative
/// is a board that is confidently wrong, which is worse.
pub(crate) struct Attribution {
    ok: HashSet<String>,
}

impl Attribution {
    pub(crate) fn build(pairs: &Files, g: &Graph, defs: &[query::DefSize]) -> Attribution {
        let mut def_count: HashMap<&str, usize> = HashMap::new();
        for d in defs {
            *def_count.entry(d.name.as_str()).or_insert(0) += 1;
        }
        // Split every file into lines ONCE. Looking a call site's line up with
        // `lines().nth()` rescanned that file from byte zero for every edge in it, which
        // is what made a 3000-file board take seconds instead of milliseconds.
        let src_of: HashMap<&str, Vec<&str>> = pairs.iter().map(|(p, s, _)| (p.as_str(), s.lines().collect())).collect();

        // (unqualified, qualified) call sites per callee.
        let mut sites: HashMap<&str, (usize, usize)> = HashMap::new();
        for (_, to, path, line) in g.edges_all() {
            let e = sites.entry(to).or_insert((0, 0));
            if qualified_call(&src_of, path, line, to) {
                e.1 += 1;
            } else {
                e.0 += 1;
            }
        }

        let ok = def_count
            .iter()
            .filter(|(_, &n)| n == 1)
            .map(|(name, _)| *name)
            .filter(|name| {
                let (unqual, qual) = sites.get(name).copied().unwrap_or((0, 0));
                // No recorded call site at all: nothing to be wrong about, keep it.
                unqual + qual == 0 || unqual >= qual
            })
            .map(|s| s.to_string())
            .collect();
        Attribution { ok }
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.ok.contains(name)
    }

    /// How many DEFINED names this filter had to set aside. Reported next to the module
    /// graph so a thin graph is read as a limit of name-based resolution, not as an
    /// architecture with no edges.
    fn ambiguous_names(&self, defs: &[query::DefSize]) -> usize {
        let mut names: HashSet<&str> = HashSet::new();
        for d in defs {
            if !self.has(&d.name) {
                names.insert(d.name.as_str());
            }
        }
        names.len()
    }
}

/// Is the call to `name` at `path:line` written with a RECEIVER in front of it —
/// `x.name(`, `p->name(`, or `Type::name(` where the qualifier is capitalised? Read from
/// the line as written, so the verdict can be checked by eye at that `path:line`.
///
/// A lowercase `::` qualifier is a module path and does not count: `query::build_graph`
/// is the very function the graph resolved, while `Vec::new` is somebody else's.
fn qualified_call(lines_of: &HashMap<&str, Vec<&str>>, path: &str, line: usize, name: &str) -> bool {
    let text = match lines_of.get(path).and_then(|ls| ls.get(line.saturating_sub(1))) {
        Some(t) => *t,
        None => return false,
    };
    let mut from = 0usize;
    while let Some(rel) = text[from..].find(name) {
        let at = from + rel;
        let before = text[..at].trim_end();
        // Only count an occurrence that really is this identifier, not a substring.
        let after_ok = text[at + name.len()..].trim_start().starts_with('(');
        let boundary = text[..at].chars().next_back().map(|c| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(true);
        if after_ok && boundary {
            if before.ends_with('.') || before.ends_with("->") {
                return true;
            }
            if let Some(head) = before.strip_suffix("::") {
                let seg = head.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
                // `Vec::new` (type) qualifies; `query::build_graph` (module) does not.
                return seg.chars().next().map(|c| c.is_ascii_uppercase()).unwrap_or(false);
            }
            return false;
        }
        from = at + name.len();
    }
    false
}

// ── MODULES (the dependency graph, aggregated from call edges) ───────────────

/// Call edges collapsed to module → module, self-edges dropped. This is the shape a
/// human draws on a whiteboard and an agent otherwise has to infer from imports.
fn module_edges(g: &Graph, at: &Attribution, defs: &[query::DefSize]) -> (Vec<ModuleEdge>, usize) {
    // Where each name is defined, by module. A name defined in several modules is a
    // homonym and cannot be resolved by name alone — unless one of those modules is the
    // caller's own, in which case ordinary scoping settles it.
    let mut homes: HashMap<&str, HashSet<&str>> = HashMap::new();
    for d in defs {
        homes.entry(d.name.as_str()).or_default().insert(module_of(&d.path));
    }

    let mut w: HashMap<(String, String), usize> = HashMap::new();
    // One unsettled call has an edge per candidate; the gap is counted in call sites.
    let mut hidden_sites: HashSet<(&str, usize, &str)> = HashSet::new();
    for (_, to_key, path, line, settled) in g.edges_keyed() {
        // The CALLER needs no name resolution at all: the edge carries the call site, and
        // the call site is in the caller's file. Only the callee has to be resolved.
        let from_mod = module_of(path);
        let to = query::name_of(to_key);
        // The call site itself named which homonym it means (`pith::cli::run`, an
        // import, an include): that is resolution, not a guess — use the definition the
        // graph settled on, even when the caller's own module has a namesake.
        if settled {
            if let Some((def_path, _)) = g.def_of_key(to_key) {
                let to_mod = module_of(def_path);
                if to_mod != from_mod {
                    *w.entry((from_mod.to_string(), to_mod.to_string())).or_insert(0) += 1;
                }
                continue;
            }
        }
        let to_mods = match homes.get(to) {
            Some(m) => m,
            None => continue, // not defined here — a library call, not architecture
        };
        // A definition of that name in the caller's own module wins: `run` calling `run`
        // is local, not a dependency on every other crate that also defines `run`.
        if to_mods.contains(from_mod) {
            continue;
        }
        // Defined in several other modules and none of them is the caller's: nothing but
        // types could tell them apart. Counted, so the gap is stated rather than implied.
        // An unsettled homonym has one edge per candidate; count the call site once.
        if to_mods.len() > 1 {
            hidden_sites.insert((path, line, to));
            continue;
        }
        // `s.lines()` and a project-defined `lines` are the same node to a name-based
        // graph. A predominantly receiver-qualified callee is the standard library
        // wearing a local name — dropped silently, because it is not a missing edge.
        if !at.has(to) {
            continue;
        }
        let to_mod = to_mods.iter().next().copied().unwrap_or_default();
        *w.entry((from_mod.to_string(), to_mod.to_string())).or_insert(0) += 1;
    }
    let mut v: Vec<ModuleEdge> = w.into_iter().map(|((from, to), weight)| ModuleEdge { from, to, weight }).collect();
    v.sort_by(|a, b| a.from.cmp(&b.from).then_with(|| b.weight.cmp(&a.weight)).then_with(|| a.to.cmp(&b.to)));
    (v, hidden_sites.len())
}

/// Module-level dependency cycles, as `a → b → a` chains. A cycle between modules is
/// the one structural fact that is always worth reporting: it is invisible in any single
/// file and it is what makes a codebase resist being changed one piece at a time.
fn cycles_in(edges: &[ModuleEdge]) -> Vec<String> {
    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in edges {
        adj.entry(&e.from).or_default().push(&e.to);
    }
    let mut nodes: Vec<&str> = adj.keys().copied().collect();
    nodes.sort_unstable();

    let mut found: Vec<String> = Vec::new();
    let mut seen_cycle: HashSet<String> = HashSet::new();
    for start in nodes {
        let mut stack: Vec<&str> = vec![start];
        let mut on_path: HashSet<&str> = HashSet::new();
        on_path.insert(start);
        walk(start, start, &adj, &mut stack, &mut on_path, &mut found, &mut seen_cycle, 0);
    }
    // Shortest first, then a hard cap: the board's job is to SAY the modules are
    // entangled and name one concrete loop, not to enumerate every circuit — a long
    // cycle list is unreadable and every entry is a rotation of the same knot.
    found.sort_by(|a, b| a.matches('→').count().cmp(&b.matches('→').count()).then_with(|| a.cmp(b)));
    found.dedup();
    found.truncate(3);
    found
}

/// Depth-bounded DFS looking for a way back to `start`. Bounded because the board only
/// needs to SAY a cycle exists; enumerating every elementary circuit is a different job
/// and an unbounded one.
#[allow(clippy::too_many_arguments)]
fn walk<'a>(
    start: &'a str,
    at: &'a str,
    adj: &HashMap<&'a str, Vec<&'a str>>,
    stack: &mut Vec<&'a str>,
    on_path: &mut HashSet<&'a str>,
    found: &mut Vec<String>,
    seen: &mut HashSet<String>,
    depth: usize,
) {
    if depth > 6 {
        return;
    }
    let nexts = match adj.get(at) {
        Some(n) => n,
        None => return,
    };
    for &next in nexts {
        if next == start && stack.len() > 1 {
            // Canonical form: rotate so the alphabetically smallest module leads, then
            // the same cycle found from three different starts is reported once.
            let mut cyc = stack.clone();
            let min_at = cyc.iter().enumerate().min_by_key(|(_, s)| **s).map(|(i, _)| i).unwrap_or(0);
            cyc.rotate_left(min_at);
            let key = cyc.join(" → ");
            if seen.insert(key.clone()) {
                found.push(format!("{} → {}", key, cyc[0]));
            }
            continue;
        }
        if on_path.contains(next) {
            continue;
        }
        on_path.insert(next);
        stack.push(next);
        walk(start, next, adj, stack, on_path, found, seen, depth + 1);
        stack.pop();
        on_path.remove(next);
    }
}

// ── CORE / HEAVY / CHURN / RISK ─────────────────────────────────────────────

/// (symbol, site, how many functions transitively reach it).
type Ranked = (String, String, usize);

/// The load-bearing symbols: most transitively reached-from. Computing the transitive
/// reach of every definition is quadratic, so this shortlists by DIRECT caller count
/// first and only expands the plausible few — the top of the list is the same either
/// way, and the board only shows the top.
fn core_symbols(g: &Graph, at: &Attribution, n: usize) -> Vec<Ranked> {
    // Reverse adjacency over ATTRIBUTABLE edges only, so reach counts real dependents.
    let mut back: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (from, to, _, _) in g.edges_all() {
        if at.has(from) && at.has(to) && from != to {
            back.entry(to).or_default().insert(from);
        }
    }
    // The shortlist this function's contract promises, and did not keep: a transitive
    // walk PER DEFINITION is quadratic, and on a few thousand symbols it dominated the
    // whole board. Direct dependents rank the plausible candidates; only those are
    // expanded. The board shows ten, so the shortlist is two orders of magnitude of slack.
    let mut cands: Vec<&str> = back.keys().copied().collect();
    cands.sort_by(|a, b| back[b].len().cmp(&back[a].len()).then_with(|| a.cmp(b)));
    cands.truncate((n * 20).max(64));

    let mut out: Vec<Ranked> = cands
        .into_iter()
        .map(|name| {
            // Transitive dependents: how much of the codebase is downstream of this.
            let mut seen: HashSet<&str> = HashSet::new();
            let mut queue: Vec<&str> = vec![name];
            while let Some(cur) = queue.pop() {
                if let Some(callers) = back.get(cur) {
                    for c in callers {
                        if seen.insert(c) {
                            queue.push(c);
                        }
                    }
                }
            }
            let site = g.def_site(name).map(|(p, l)| format!("{}:{}", p, l)).unwrap_or_default();
            (name.to_string(), site, seen.len())
        })
        .collect();
    out.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    out.truncate(n);
    out
}

/// (symbol, site, lines, direct callers) — the longest definitions.
/// (label, site, lines, count) — `count` is callers for HEAVY, reach for RISK, and
/// None when a name-based graph merged homonyms so no honest number exists.
type Heavy = (String, String, usize, Option<usize>);

fn heavy_symbols(defs: &[query::DefSize], g: &Graph, at: &Attribution, n: usize) -> Vec<Heavy> {
    defs.iter()
        .take(n)
        .map(|d| {
            // Two functions can share a name (`emit_text` in two files, `run` in five),
            // and a bare name would make the row ambiguous — and its caller count
            // meaningless, since a name-based graph merges the homonyms. Qualify the row
            // by file stem, and report the caller count as unknown when it is merged.
            let file = d.path.rsplit('/').next().unwrap_or(&d.path);
            let stem = file.split_once('.').map(|(s, _)| s).unwrap_or(file);
            let callers = if at.has(&d.name) { Some(g.caller_count(&d.name)) } else { None };
            (format!("{}@{}", d.name, stem), format!("{}:{}", d.path, d.line), d.lines, callers)
        })
        .collect()
}

/// (file, commits touching it) over the last `depth` commits, most-touched first.
/// One `git log --name-only` call, not one call per file.
fn churn_files(depth: usize, n: usize) -> Vec<(String, usize)> {
    if !peel::git::in_repo() {
        return Vec::new();
    }
    let max = format!("--max-count={}", depth);
    let out = match peel::git::run(&["log", "--name-only", "--format=", &max]) {
        Some(o) => o,
        None => return Vec::new(),
    };
    let mut counts: HashMap<String, usize> = HashMap::new();
    for line in out.lines() {
        let f = line.trim();
        if !f.is_empty() {
            *counts.entry(f.to_string()).or_insert(0) += 1;
        }
    }
    let mut v: Vec<(String, usize)> = counts.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v.truncate(n);
    v
}

/// (symbol, site, lines, reach) — big AND widely reached AND covered by no test.
///
/// Each of those three facts is available on its own from `pith big`, `pith impact` and
/// `pith brief`. Their INTERSECTION is the actionable list, and it is the one thing an
/// agent will not assemble by itself because it costs three separate passes.
fn risk_symbols(defs: &[query::DefSize], g: &Graph, n: usize) -> Vec<Heavy> {
    // "Big" relative to this codebase, not to an absolute line count: the median body
    // of a Rust crate and of a C file are not the same size.
    let median = if defs.is_empty() { 0 } else { defs[defs.len() / 2].lines };
    let big = (median * 2).max(20);

    let mut out: Vec<Heavy> = defs
        .iter()
        .filter(|d| d.lines >= big)
        .filter_map(|d| {
            let (reach, covered) = g.impact(&d.name);
            if covered || reach.is_empty() {
                return None;
            }
            Some((d.name.clone(), format!("{}:{}", d.path, d.line), d.lines, Some(reach.len())))
        })
        .collect();
    // Most reached first — a long untested function nothing depends on is not the one
    // to fix first.
    out.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| b.2.cmp(&a.2)).then_with(|| a.0.cmp(&b.0)));
    out.truncate(n);
    out
}

// ── rendering ───────────────────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
fn emit_text(
    g: &Graph,
    shape: &Shape,
    project: &crate::project::Project,
    modules: &[ModuleEdge],
    hidden_edges: usize,
    ambiguous: usize,
    cycles: &[String],
    core: &[Ranked],
    heavy: &[Heavy],
    churn: &[(String, usize)],
    risk: &[Heavy],
    dead: &[(String, String, usize)],
) {
    let title = std::env::current_dir()
        .ok()
        .and_then(|d| d.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_else(|| "repo".to_string());
    println!("╭─ GROVE · {} ─────────────────────────────────────", title);

    println!(
        "│ SHAPE    {} files · {} lines · {}",
        shape.files,
        shape.lines,
        shape.langs.join(", ")
    );
    let (mods, more) = cap(&shape.per_module, 6);
    let listed: Vec<String> = mods.iter().map(|(m, f, l)| format!("{} {}L/{}f", m, l, f)).collect();
    if !listed.is_empty() {
        println!("│          {}{}", listed.join(" · "), tail(more));
    }

    emit_project(project);

    let entries = entry_counts(g);
    println!(
        "│ ENTRY    {} entry points · {} exported · {} tests · {} callback-wired",
        entries.0, entries.1, entries.2, entries.3
    );

    if modules.is_empty() {
        println!("│ MODULES  (single module — no cross-module calls)");
    } else {
        let mut by_from: Vec<(&str, Vec<String>)> = Vec::new();
        for e in modules {
            match by_from.last_mut() {
                Some((f, deps)) if *f == e.from => deps.push(format!("{}({})", e.to, e.weight)),
                _ => by_from.push((&e.from, vec![format!("{}({})", e.to, e.weight)])),
            }
        }
        let (shown, more) = cap(&by_from, 8);
        for (i, (from, deps)) in shown.iter().enumerate() {
            let label = if i == 0 { "MODULES " } else { "        " };
            println!("│ {} {} → {}", label, from, deps.join(", "));
        }
        if more > 0 {
            println!("│          … +{} more modules", more);
        }
    }
    if hidden_edges > 0 {
        println!(
            "│          (+{} edge(s) unresolved: the callee is a homonym defined outside the caller's module — {} such names here, `zest pith defs <name>`)",
            hidden_edges, ambiguous
        );
    }
    for c in cycles {
        println!("│          ⚠ CYCLE  {}", c);
    }

    if !core.is_empty() {
        let s: Vec<String> = core.iter().map(|(n, _, r)| format!("{} ({})", n, r)).collect();
        println!("│ CORE     {}", s.join(" · "));
        println!("│          (n) = functions that transitively reach it");
    }
    if !heavy.is_empty() {
        let s: Vec<String> = heavy
            .iter()
            .map(|(n, _, l, c)| match c {
                Some(c) => format!("{} {}L/{}c", n, l, c),
                None => format!("{} {}L/?c", n, l),
            })
            .collect();
        println!("│ HEAVY    {}", s.join(" · "));
    }
    if !churn.is_empty() {
        let s: Vec<String> = churn.iter().map(|(f, c)| format!("{} ({})", f, c)).collect();
        println!("│ CHURN    {}", s.join(" · "));
    }
    if risk.is_empty() {
        println!("│ RISK     none — every big, widely-reached function has a covering test");
    } else {
        for (i, (n, site, lines, reach)) in risk.iter().enumerate() {
            let label = if i == 0 { "RISK    " } else { "        " };
            println!("│ {} {}  {}L · {} reach it · NO covering test  ({})", label, n, lines, reach.unwrap_or(0), site);
        }
    }
    if dead.is_empty() {
        println!("│ DEAD     none unreachable from an entry point");
    } else {
        let (shown, more) = cap(dead, 5);
        let s: Vec<String> = shown.iter().map(|(n, _, _)| n.clone()).collect();
        let guarded = dead.iter().filter(|(_, p, l)| g.guard(p, *l).is_some()).count();
        let note = if guarded > 0 { format!(" ({} behind a build condition — may be live in another build)", guarded) } else { String::new() };
        println!("│ DEAD     {} unreachable{}: {}{}", dead.len(), note, s.join(", "), tail(more));
    }

    println!("├─ DECIDE ──────────────────────────────────────────");
    for line in decide(shape, project, cycles, core, risk, dead) {
        println!("│ • {}", line);
    }
    println!("╰──────────────────────────────────────────────────");
}

/// The half of orientation that is not in the AST: which ecosystems this repo declares,
/// and the commands they define. An agent that knows what the code IS and cannot build
/// it has learned half of nothing.
fn emit_project(p: &crate::project::Project) {
    if p.is_empty() {
        println!("│ PROJECT  no manifest, CI or README at the root — a bare source tree");
        return;
    }
    if !p.chains.is_empty() {
        let names: Vec<String> = p.chains.iter().map(|c| format!("{} ({})", c.name, c.manifest)).collect();
        let (listed, more) = cap(&names, 4);
        println!("│ PROJECT  {}{}", listed.join(" · "), tail(more));
    }
    // The first toolchain that defines each verb wins: a repo with both a Makefile and
    // Cargo.toml is built the way its own manifest says, not the way its language does.
    let pick = |f: fn(&crate::project::Toolchain) -> Option<String>| -> Option<String> {
        p.chains.iter().find_map(f)
    };
    let mut line: Vec<String> = Vec::new();
    if let Some(b) = pick(|c| c.build.clone()) {
        line.push(format!("build: {}", b));
    }
    if let Some(t) = pick(|c| c.test.clone()) {
        line.push(format!("test: {}", t));
    }
    if let Some(r) = pick(|c| c.run.clone()) {
        line.push(format!("run: {}", r));
    }
    if !line.is_empty() {
        println!("│          {}", line.join(" · "));
    }
    if !p.scripts.is_empty() {
        let (listed, more) = cap(&p.scripts, 6);
        println!("│ SCRIPTS  {}{}", listed.join(" · "), tail(more));
    }
    let mut aux: Vec<String> = Vec::new();
    if p.ci.is_empty() {
        aux.push("CI: none".to_string());
    } else {
        let (listed, more) = cap(&p.ci, 3);
        aux.push(format!("CI: {}{}", listed.join(", "), tail(more)));
    }
    if !p.docs.is_empty() {
        let (listed, more) = cap(&p.docs, 4);
        aux.push(format!("docs: {}{}", listed.join(", "), tail(more)));
    }
    if let Some(l) = &p.license {
        aux.push(format!("license: {}", l));
    }
    if !p.containers.is_empty() {
        let (listed, more) = cap(&p.containers, 2);
        aux.push(format!("env: {}{}", listed.join(", "), tail(more)));
    }
    println!("│          {}", aux.join(" · "));
}

fn tail(more: usize) -> String {
    if more == 0 {
        String::new()
    } else {
        format!(" … +{} more", more)
    }
}

/// (entry points, exported, tests, callback-wired) — the counts, not the names: an
/// agent orienting itself wants the magnitude, and `pith reachable`/`dead` give names.
fn entry_counts(g: &Graph) -> (usize, usize, usize, usize) {
    let entries = g.entry_points();
    let exported = g.exported_names().len();
    let tests = entries.iter().filter(|n| g.is_test(n)).count();
    let cb = entries.iter().filter(|n| g.is_value_referenced(n)).count();
    (entries.len(), exported, tests, cb)
}

/// Fact → action, the same contract as magnus's DECIDE block: every line names a fact
/// the board just showed and the next command to run on it. No advice without evidence.
fn decide(
    shape: &Shape,
    project: &crate::project::Project,
    cycles: &[String],
    core: &[Ranked],
    risk: &[Heavy],
    dead: &[(String, String, usize)],
) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(t) = project.chains.iter().find_map(|c| c.test.clone()) {
        out.push(format!("verify anything you change with `{}` — that is what this repo declares as its test command.", t));
    } else if !project.chains.is_empty() {
        out.push("no test command is declared by any manifest here — find out what green means before you change anything.".to_string());
    }
    if let Some((name, _, lines, reach)) = risk.first() {
        out.push(format!(
            "start at {} — {} lines, {} functions reach it, NO covering test. Read it with `zest pith show {}`, and write the test before touching it.",
            name, lines, reach.unwrap_or(0), name
        ));
    }
    if let Some((name, _, reach)) = core.first() {
        out.push(format!(
            "{} is the spine ({} functions reach it) — `zest {}` before changing anything near it; its blast radius is the whole repo.",
            name, reach, name
        ));
    }
    if let Some(c) = cycles.first() {
        out.push(format!(
            "module cycle {} — these cannot be changed or tested independently. `zest pith path <a-symbol> <b-symbol>` shows the edge that closes it.",
            c
        ));
    }
    if let Some((biggest, _, _)) = shape.per_module.first() {
        out.push(format!("`{}` is the biggest module — start reading there, and `zest grove map` again after you have.", biggest));
    }
    if !dead.is_empty() {
        out.push(format!(
            "{} definitions are unreachable from any entry point — `zest pith dead` lists them. Source-level only: check build flags before deleting.",
            dead.len()
        ));
    }
    out.push("to document any symbol on this board: `zest grove doc <symbol>`, then prove what you wrote with `zest grove check <file.md>`.".to_string());
    out
}

#[allow(clippy::too_many_arguments)]
fn emit_json(
    g: &Graph,
    shape: &Shape,
    project: &crate::project::Project,
    modules: &[ModuleEdge],
    hidden_edges: usize,
    cycles: &[String],
    core: &[Ranked],
    heavy: &[Heavy],
    churn: &[(String, usize)],
    risk: &[Heavy],
    dead: &[(String, String, usize)],
) {
    let j = pith::output::jstr;
    let entries = entry_counts(g);
    let mods: Vec<String> = shape
        .per_module
        .iter()
        .map(|(m, f, l)| format!(r#"{{"module":{},"files":{},"lines":{}}}"#, j(m), f, l))
        .collect();
    let edges: Vec<String> = modules
        .iter()
        .map(|e| format!(r#"{{"from":{},"to":{},"calls":{}}}"#, j(&e.from), j(&e.to), e.weight))
        .collect();
    let ranked = |v: &[Ranked]| -> String {
        v.iter()
            .map(|(n, s, r)| format!(r#"{{"symbol":{},"site":{},"reach":{}}}"#, j(n), j(s), r))
            .collect::<Vec<_>>()
            .join(",")
    };
    let sized = |v: &[Heavy]| -> String {
        v.iter()
            .map(|(n, s, l, c)| {
                let c = c.map(|v| v.to_string()).unwrap_or_else(|| "null".to_string());
                format!(r#"{{"symbol":{},"site":{},"lines":{},"n":{}}}"#, j(n), j(s), l, c)
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    let chains: Vec<String> = project
        .chains
        .iter()
        .map(|c| {
            let o = |v: &Option<String>| v.as_ref().map(|x| j(x)).unwrap_or_else(|| "null".to_string());
            format!(
                r#"{{"name":{},"manifest":{},"build":{},"test":{},"run":{}}}"#,
                j(c.name), j(&c.manifest), o(&c.build), o(&c.test), o(&c.run)
            )
        })
        .collect();
    let strs = |v: &[String]| v.iter().map(|x| j(x)).collect::<Vec<_>>().join(",");
    let project_json = format!(
        r#"{{"toolchains":[{}],"scripts":[{}],"ci":[{}],"docs":[{}],"license":{},"env":[{}]}}"#,
        chains.join(","),
        strs(&project.scripts),
        strs(&project.ci),
        strs(&project.docs),
        project.license.as_ref().map(|l| j(l)).unwrap_or_else(|| "null".to_string()),
        strs(&project.containers),
    );
    println!(
        r#"{{"files":{},"lines":{},"langs":[{}],"project":{},"modules":[{}],"module_edges":[{}],"cycles":[{}],"hidden_edges":{},"entry_points":{},"exported":{},"tests":{},"callbacks":{},"core":[{}],"heavy":[{}],"churn":[{}],"risk":[{}],"dead":{}}}"#,
        shape.files,
        shape.lines,
        shape.langs.iter().map(|l| j(l)).collect::<Vec<_>>().join(","),
        project_json,
        mods.join(","),
        edges.join(","),
        cycles.iter().map(|c| j(c)).collect::<Vec<_>>().join(","),
        hidden_edges,
        entries.0,
        entries.1,
        entries.2,
        entries.3,
        ranked(core),
        sized(heavy),
        churn.iter().map(|(f, c)| format!(r#"{{"file":{},"commits":{}}}"#, j(f), c)).collect::<Vec<_>>().join(","),
        sized(risk),
        dead.len(),
    );
}
