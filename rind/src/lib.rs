//! rind — a runtime probe for AI agents. Where pith answers "where is the code",
//! rind answers "what is it actually doing right now": is this service/process up,
//! and if not, why — as one deterministic line, not 500 lines of logs.

pub mod cli;
pub mod probe;

use probe::Report;

/// Render a Report as the human/agent verdict line (+ capped error context).
pub fn render_text(r: &Report, log_lines: usize) -> String {
    let mut facts = Vec::new();
    if let Some(p) = r.pid {
        facts.push(format!("pid={}", p));
    }
    if let Some(e) = r.exit_status {
        if e != 0 {
            facts.push(format!("exit={}", e));
        }
    }
    if let Some(n) = r.restarts {
        if n > 0 {
            facts.push(format!("restarts={}", n));
        }
    }
    if let Some(s) = &r.since {
        facts.push(format!("since={}", s));
    }
    let facts = if facts.is_empty() { String::new() } else { format!("  [{}]", facts.join(" ")) };

    let mut out = format!("{}: {} — {}{}", r.name, r.state.tag(), r.reason, facts);
    for line in r.errors.iter().rev().take(log_lines).rev() {
        out.push_str(&format!("\n  ┆ {}", line));
    }
    out
}

/// Render a Report as one JSON object.
pub fn render_json(r: &Report) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let errs: Vec<String> = r.errors.iter().map(|e| format!("\"{}\"", esc(e))).collect();
    format!(
        r#"{{"name":"{}","kind":"{}","state":"{}","reason":"{}","pid":{},"exit":{},"restarts":{},"since":{},"errors":[{}]}}"#,
        esc(&r.name),
        r.kind,
        r.state.tag(),
        esc(&r.reason),
        r.pid.map(|p| p.to_string()).unwrap_or_else(|| "null".into()),
        r.exit_status.map(|e| e.to_string()).unwrap_or_else(|| "null".into()),
        r.restarts.map(|n| n.to_string()).unwrap_or_else(|| "null".into()),
        r.since.as_ref().map(|s| format!("\"{}\"", esc(s))).unwrap_or_else(|| "null".into()),
        errs.join(","),
    )
}
