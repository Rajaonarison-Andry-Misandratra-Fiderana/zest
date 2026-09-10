//! magnus — the decision board. It doesn't search or probe itself; it orchestrates
//! pith (static code truth) and rind (runtime truth), joins their facts into one
//! mind-map, and — the point — derives DECIDE hints: rules that connect the facts to
//! the next action, so an agent stops re-analysing and moves.
//!
//! Pure in, pure out — the gather() layer builds the facts (in-process, via the pith +
//! rind libraries); everything here is a pure function of those Facts, so the board and
//! hint rules stay unit-testable without any tool live.

pub mod cli;
pub mod gather;

/// Everything magnus learned about a target, from every tool. Any field may be empty
/// (a tool didn't resolve it) — the board and hints degrade gracefully.
#[derive(Default, Debug)]
pub struct Facts {
    pub name: String,
    // ── code (pith brief) ──
    pub in_code: bool,
    pub site: String,        // path:line of the definition
    pub sig: String,         // signature line
    pub doc: String,         // first line of the doc-comment
    pub calls: Vec<String>,  // callees
    pub callers: Vec<String>, // "name (path:line)"
    pub blast: usize,        // transitive reverse-reachable count (impact)
    pub depth: usize,
    pub tested: bool,
    pub reachable: Option<bool>, // reachable from an entry point? None = unknown
    /// How many distinct definitions share this name tree-wide. >1 means the call graph
    /// (name-resolved, not scope-resolved) MERGES callers/calls/blast across all of them —
    /// the board's relational facts are then a union, not this one definition's. Surfaced
    /// so the agent disambiguates instead of trusting a merged board.
    pub homonyms: usize,
    // ── change (pith history) ──
    pub last_change: String, // "hash date subject"
    /// Files that historically change in the same commits as this one (git coupling) —
    /// top few as "name (pct%)". The habitual coupling static analysis can't see.
    pub coupled: Vec<String>,
    // ── indirect dispatch (pith dispatch) ──
    pub dispatch_sites: usize,
    // ── broad symbol index (pith symbols) ──
    pub exact_sym: bool,     // an exact symbol exists (fn/type/field/macro/enum)
    pub sym_kind: String,    // friendly kind of the exact symbol ("field", "macro", …)
    pub related: Vec<String>, // defined symbols whose name CONTAINS the query (near-misses)
    pub grep_hits: usize,    // literal textual occurrences of the token (config keys, comments)
    // ── runtime (rind) ──
    pub runtime_found: bool,
    pub runtime_state: String, // RUNNING / FAILED / INACTIVE / NOT-FOUND
    pub runtime_reason: String,
    /// Proof-of-link: this repo actually BUILDS/SHIPS a binary or unit of this name
    /// (an `executable()`/`add_executable`/`[[bin]]`/`<name>.service`/`ExecStart`). A
    /// runtime match with no such proof is a homonym and must NOT drive the decision.
    pub runtime_linked: bool,
}

impl Facts {
    /// Does this name exist in the code at all — as a callable def OR any broad symbol?
    pub fn exists_in_code(&self) -> bool {
        self.in_code || self.exact_sym
    }
    /// Is the exact symbol a callable function/method (so caller/blast/dead hints apply)?
    /// A struct field, macro, enum constant or type is NOT callable.
    fn callable(&self) -> bool {
        self.in_code && matches!(self.sym_kind.as_str(), "" | "function" | "prototype" | "method")
    }
}

/// Derive the DECIDE hints — the reasoning accelerator. Each hint ties a fact (or a
/// combination) to a concrete next move, so the agent doesn't re-derive it.
pub fn decide(f: &Facts) -> Vec<String> {
    let mut h = Vec::new();
    let exists = f.exists_in_code();

    // ── false-negative contract ────────────────────────────────────────────────
    // "NOT FOUND / hallucinated" is emitted ONLY when THREE independent sources are
    // all empty: no callable def, no broad symbol, no near-miss, no literal text, no
    // linked runtime. Anything less is a specific, non-accusatory hint — the tool must
    // never call a real field/macro/config-key a hallucination.
    if !exists && !f.runtime_linked {
        if f.related.is_empty() && f.grep_hits == 0 && !f.runtime_found {
            h.push(format!(
                "⚠ '{}' NOT FOUND anywhere — no symbol, no near-miss, no text match, no linked service. Likely a hallucinated name; verify before citing it.",
                f.name
            ));
            return h;
        }
        if !f.related.is_empty() {
            h.push(format!(
                "no symbol named exactly '{}', but {} related symbol(s) exist: {}. This is REAL code, not a phantom — did you mean one of these? (`pith symbols {}`).",
                f.name, f.related.len(), join_cap(&f.related, 8), f.name
            ));
        }
        if f.grep_hits > 0 {
            h.push(format!(
                "no DEFINED symbol '{}', but {} literal text occurrence(s) — a config key, macro arg, comment or filename. Inspect with `pith grep {}`; not necessarily wrong.",
                f.name, f.grep_hits, f.name
            ));
        }
        if f.runtime_found {
            h.push(format!(
                "note: a systemd unit/process named '{}' exists but this repo does not build or ship it (no executable/unit declaration) — a NAME COLLISION, unrelated to the code. Ignored; run `rind why {}` only if you truly meant the service.",
                f.name, f.name
            ));
        }
        if h.is_empty() {
            h.push(format!("'{}' — no strong signal; inspect with `pith symbols {}` / `pith grep {}`.", f.name, f.name, f.name));
        }
        return h;
    }

    // Runtime dominates ONLY when the link is proven (repo builds/ships this unit). An
    // unlinked runtime match against a real code symbol is a homonym — demote it.
    if f.runtime_found && f.runtime_linked {
        match f.runtime_state.as_str() {
            "FAILED" | "INACTIVE" => h.push(format!(
                "⚠ RUNTIME {}: {} — the bug may be RUNTIME, not code. Fix/inspect the process first (`rind why {}`), don't edit blindly.",
                f.runtime_state, f.runtime_reason, f.name
            )),
            "RUNNING" => h.push("runtime is up — this is a code/logic question, not a dead process.".into()),
            _ => {}
        }
    } else if f.runtime_found && exists {
        h.push(format!(
            "note: a service named '{}' exists but is not proven related to this code symbol (repo declares no such binary/unit) — treating as a homonym, not driving the decision.",
            f.name
        ));
    }

    // Non-callable symbol (field / macro / enum constant / type): caller/blast/dead
    // reasoning doesn't apply — steer to the right verbs instead.
    if f.exact_sym && !f.callable() {
        h.push(format!(
            "'{}' is a {} (not a function) — trace it with `pith writes {}` (mutations) and `pith refs {}` (uses); callers/blast/dead don't apply.",
            f.name, if f.sym_kind.is_empty() { "symbol" } else { &f.sym_kind }, f.name, f.name
        ));
    }

    if f.callable() {
        if f.homonyms > 1 {
            h.push(format!(
                "⚠ {} definitions share the name '{}' — each is its own node in the graph, but a query for the bare name answers as the UNION of them. Pin the one you mean (`pith defs {}`, then `--path` to scope) before trusting any relational fact.",
                f.homonyms, f.name, f.name
            ));
        }
        if f.reachable == Some(false) {
            h.push(format!(
                "⚠ SOURCE-LEVEL DEAD — '{}' is not reachable from main/callbacks/tests. Is this code even live? Confirm (`pith reachable {}`) before spending time here.",
                f.name, f.name
            ));
        }
        if f.blast >= 8 {
            h.push(format!(
                "HIGH blast radius ({} reach it) — change the body with `pith apply {} --check \"<build/test>\"`, not by hand; re-check callers after.",
                f.blast, f.name
            ));
        } else if f.blast == 0 && f.callers.is_empty() {
            h.push("no callers — an entry point or dead code. Confirm it's reachable before assuming this path runs.".into());
        }

        if !f.tested {
            h.push("NO test covers it — prove your change with `pith verify`, and consider a regression test.".to_string());
        } else {
            h.push(format!("a test does cover it — `pith tests {}` names which, so you can run exactly that before and after.", f.name));
        }
        h.push(format!("about to change it? `pith ctx {}` is the body plus every helper's signature plus every caller, in one call — then land it with `pith edit --plan F --check '<build/test>'`.", f.name));

        if f.dispatch_sites > 0 {
            h.push(format!(
                "wired as a callback ({} dispatch site(s)) — indirect callers exist; `pith callers` is INCOMPLETE here, check `pith dispatch {}`.",
                f.dispatch_sites, f.name
            ));
        }

        if !f.last_change.is_empty() {
            h.push(format!(
                "last change: {} — if this is a regression, suspect that commit first (`pith history {}`).",
                f.last_change, f.name
            ));
        }

        if !f.coupled.is_empty() {
            h.push(format!(
                "usually changes WITH: {} — after editing, check those too (habitual coupling; `pith cochange {}`).",
                join_cap(&f.coupled, 4), f.name
            ));
        }
    }

    if h.is_empty() {
        h.push("facts gathered; no strong signal — proceed with the code dossier above.".into());
    }
    h
}

/// Render the mind-map board an agent reads.
pub fn render(f: &Facts) -> String {
    let mut s = String::new();
    s.push_str(&format!("╭─ MAGNUS · {} {}\n", f.name, "─".repeat(40)));

    if f.in_code {
        if f.homonyms > 1 {
            s.push_str(&format!(
                "│ ⚠ HOMONYM {} definitions named '{}' — CALLERS/CALLS/BLAST below MERGE across all of them (name-resolved, not scope). Disambiguate: `pith defs {}`\n",
                f.homonyms, f.name, f.name
            ));
        }
        s.push_str(&format!("│ CODE     {}\n", f.site));
        if !f.sig.is_empty() {
            s.push_str(&format!("│          {}\n", f.sig));
        }
        if !f.doc.is_empty() {
            s.push_str(&format!("│          ↳ {}\n", trunc(&f.doc, 90)));
        }
        if !f.calls.is_empty() {
            s.push_str(&format!("│ CALLS    {}\n", join_cap(&f.calls, 10)));
        }
        s.push_str(&format!(
            "│ CALLERS  {}\n",
            if f.callers.is_empty() { "(none direct)".to_string() } else { join_cap(&f.callers, 6) }
        ));
        s.push_str(&format!(
            "│ BLAST    {} reach it (depth {}) · {}{}\n",
            f.blast,
            f.depth,
            if f.tested { "covered by a test" } else { "⚠ NO test" },
            match f.reachable {
                Some(false) => " · ⚠ SOURCE-DEAD",
                Some(true) => " · live",
                None => "",
            }
        ));
        if f.dispatch_sites > 0 {
            s.push_str(&format!("│ DISPATCH {} callback-wiring site(s)\n", f.dispatch_sites));
        }
        if !f.last_change.is_empty() {
            s.push_str(&format!("│ CHANGED  {}\n", trunc(&f.last_change, 80)));
        }
        if !f.coupled.is_empty() {
            s.push_str(&format!("│ COUPLED  {}\n", trunc(&f.coupled.join(", "), 80)));
        }
    } else if f.exact_sym {
        // A real symbol that isn't a callable def (field / macro / enum / type).
        let kind = if f.sym_kind.is_empty() { "symbol" } else { &f.sym_kind };
        s.push_str(&format!("│ CODE     {}  ({})\n", f.site, kind));
    } else {
        s.push_str("│ CODE     (no definition found)\n");
        if !f.related.is_empty() {
            s.push_str(&format!("│ RELATED  {}\n", join_cap(&f.related, 8)));
        }
        if f.grep_hits > 0 {
            s.push_str(&format!("│ TEXT     {} literal occurrence(s) (config key / comment / filename)\n", f.grep_hits));
        }
    }

    if f.runtime_found {
        let link = if f.runtime_linked { "" } else { "   [name collision — not built by this repo]" };
        s.push_str(&format!("│ RUNTIME  {} — {}{}\n", f.runtime_state, trunc(&f.runtime_reason, 60), link));
    }

    s.push_str(&format!("├─ DECIDE {}\n", "─".repeat(50)));
    for hint in decide(f) {
        s.push_str(&format!("│ • {}\n", hint));
    }
    s.push_str(&format!("╰{}\n", "─".repeat(66)));
    s
}

/// Structured board for tooling: the facts + derived hints as one JSON object.
pub fn render_json(f: &Facts) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let arr = |v: &[String]| v.iter().map(|s| format!("\"{}\"", esc(s))).collect::<Vec<_>>().join(",");
    format!(
        r#"{{"name":"{}","in_code":{},"exact_sym":{},"sym_kind":"{}","site":"{}","sig":"{}","calls":[{}],"callers":[{}],"related":[{}],"grep_hits":{},"blast":{},"depth":{},"tested":{},"reachable":{},"dispatch_sites":{},"last_change":"{}","coupled":[{}],"runtime":{{"found":{},"linked":{},"state":"{}","reason":"{}"}},"decide":[{}]}}"#,
        esc(&f.name), f.in_code, f.exact_sym, esc(&f.sym_kind), esc(&f.site), esc(&f.sig),
        arr(&f.calls), arr(&f.callers), arr(&f.related), f.grep_hits,
        f.blast, f.depth, f.tested,
        f.reachable.map(|b| b.to_string()).unwrap_or_else(|| "null".into()),
        f.dispatch_sites, esc(&f.last_change), arr(&f.coupled),
        f.runtime_found, f.runtime_linked, esc(&f.runtime_state), esc(&f.runtime_reason),
        arr(&decide(f)),
    )
}

fn trunc(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n).collect::<String>())
    } else {
        s.to_string()
    }
}

fn join_cap(v: &[String], n: usize) -> String {
    if v.len() > n {
        format!("{}, … +{}", v[..n].join(", "), v.len() - n)
    } else {
        v.join(", ")
    }
}
