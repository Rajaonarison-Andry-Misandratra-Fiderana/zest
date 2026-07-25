//! magnus — the decision board. It doesn't search or probe itself; it orchestrates
//! pith (static code truth) and rind (runtime truth), joins their facts into one
//! mind-map, and — the point — derives DECIDE hints: rules that connect the facts to
//! the next action, so an agent stops re-analysing and moves.
//!
//! Pure text in, pure text out — the gather() layer shells out; everything here is a
//! pure function of the gathered Facts, so it's unit-testable without pith/rind live.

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
    // ── change (pith history) ──
    pub last_change: String, // "hash date subject"
    // ── indirect dispatch (pith dispatch) ──
    pub dispatch_sites: usize,
    // ── runtime (rind) ──
    pub runtime_found: bool,
    pub runtime_state: String, // RUNNING / FAILED / INACTIVE / NOT-FOUND
    pub runtime_reason: String,
}

/// Derive the DECIDE hints — the reasoning accelerator. Each hint ties a fact (or a
/// combination) to a concrete next move, so the agent doesn't re-derive it.
pub fn decide(f: &Facts) -> Vec<String> {
    let mut h = Vec::new();

    if !f.in_code && !f.runtime_found {
        h.push(format!(
            "⚠ '{}' NOT FOUND in code or runtime — likely a hallucinated name. Verify before citing it.",
            f.name
        ));
        return h; // nothing else is trustworthy
    }

    // Runtime dominates: if the process is down, the code may be innocent.
    match f.runtime_state.as_str() {
        "FAILED" | "INACTIVE" => h.push(format!(
            "⚠ RUNTIME {}: {} — the bug may be RUNTIME, not code. Fix/inspect the process first (`rind why {}`), don't edit blindly.",
            f.runtime_state, f.runtime_reason, f.name
        )),
        "RUNNING" => h.push("runtime is up — this is a code/logic question, not a dead process.".into()),
        _ => {}
    }

    if f.in_code {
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
            h.push(format!(
                "NO test covers it — prove your change with `pith verify` and consider a regression test.",
            ));
        }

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
    } else {
        s.push_str("│ CODE     (no definition found)\n");
    }

    if f.runtime_found {
        s.push_str(&format!("│ RUNTIME  {} — {}\n", f.runtime_state, trunc(&f.runtime_reason, 70)));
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
        r#"{{"name":"{}","in_code":{},"site":"{}","sig":"{}","calls":[{}],"callers":[{}],"blast":{},"depth":{},"tested":{},"reachable":{},"dispatch_sites":{},"last_change":"{}","runtime":{{"found":{},"state":"{}","reason":"{}"}},"decide":[{}]}}"#,
        esc(&f.name), f.in_code, esc(&f.site), esc(&f.sig),
        arr(&f.calls), arr(&f.callers),
        f.blast, f.depth, f.tested,
        f.reachable.map(|b| b.to_string()).unwrap_or_else(|| "null".into()),
        f.dispatch_sites, esc(&f.last_change),
        f.runtime_found, esc(&f.runtime_state), esc(&f.runtime_reason),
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
