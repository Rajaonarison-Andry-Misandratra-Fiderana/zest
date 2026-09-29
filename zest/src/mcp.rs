//! `zest mcp` — zest as an MCP server over stdio, so an agent calls it as a native tool
//! instead of through a shell (no Bash permission, no quoting, the exit code kept).
//!
//! One tool, `zest`, taking the same argument vector as the CLI: every verb is already
//! documented in `zest guide`, and a tool per verb would be forty schemas that drift from
//! the CLI they wrap. Each call re-runs this binary, so the server holds no state and a
//! panic in one query cannot take the session down.

use serde_json::{json, Value};
use std::io::{BufRead, Write};

const PROTOCOL: &str = "2025-06-18";

const DESCRIPTION: &str = "Deterministic code navigation (exact AST + git, no LLM, no index) for C, C++, Rust, JS, TS/TSX, PHP, Python, Go, Java, Ruby, C#, Kotlin. \
Use it BEFORE grep/find/reading files for any structural question. `args` is the zest command line without `zest`:\n\
- [\"grove\",\"map\"] — what is this codebase: shape, module graph, core symbols, churn, RISK, dead code, build/test/run\n\
- [\"<symbol>\"] — one board: signature, callers, callees, blast radius, tested?, last commit\n\
- [\"<file>:<line>\"] — the symbol that owns a line (compiler error, panic frame) · [\"<file>\"] — its skeleton\n\
- [\"pith\",\"callers|callees|show|ctx|brief|writes|reads|dispatch|impact|tests|dead|big\",\"<sym>\"] — one precise fact\n\
- [\"pith\",\"verify\",\"exists|calls|writes|cite\",…] — exit 1 = the claim is false\n\
- [\"pith\",\"changed\"] — symbols touched by the uncommitted diff, with blast radius\n\
- [\"peel\",\"suspects\",\"<sym>\"] — which commit probably broke it · [\"rind\",\"why\",\"<service>\"] — runtime state\n\
- [\"grove\",\"doc\",\"<sym>\"] / [\"grove\",\"check\",\"<file.md>\"] — facts to document, proof the docs are true\n\
- [\"guide\"] — the full brief. Exit 0 = found, 1 = no match / refuted (an answer, not a failure), 2 = usage error.";

fn tools() -> Value {
    json!({
        "tools": [{
            "name": "zest",
            "description": DESCRIPTION,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "args": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "The zest command line, one element per argument, e.g. [\"pith\",\"callers\",\"build_graph\"]"
                    },
                    "cwd": {
                        "type": "string",
                        "description": "Directory to run in (default: the server's). zest scopes every walk to its git top-level."
                    }
                },
                "required": ["args"]
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": false }
        }]
    })
}

/// Run one zest command line in a child process and fold stdout, stderr and the exit
/// code into the text an agent reads.
fn call(args: &Value) -> Value {
    let argv: Vec<String> = match args.get("args").and_then(|a| a.as_array()) {
        Some(a) => a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect(),
        None => return tool_error("`args` must be an array of strings, e.g. [\"grove\",\"map\"]"),
    };
    if argv.is_empty() {
        return tool_error("`args` is empty — try [\"guide\"] or [\"grove\",\"map\"]");
    }
    if argv[0] == "mcp" {
        return tool_error("`zest mcp` is this server; call a tool verb instead");
    }
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => return tool_error(&format!("cannot locate the zest binary: {}", e)),
    };
    let mut cmd = std::process::Command::new(exe);
    cmd.args(&argv).stdin(std::process::Stdio::null());
    if let Some(dir) = args.get("cwd").and_then(|c| c.as_str()) {
        cmd.current_dir(dir);
    }
    let out = match cmd.output() {
        Ok(o) => o,
        Err(e) => return tool_error(&format!("cannot run zest: {}", e)),
    };
    let code = out.status.code().unwrap_or(-1);
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    let err = String::from_utf8_lossy(&out.stderr);
    if !err.trim().is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(err.trim_end());
        text.push('\n');
    }
    text.push_str(&format!("[exit {}]", code));
    // Exit 1 is "no match" / "refuted" — an answer. Only a usage error or a crash is one.
    json!({ "content": [{ "type": "text", "text": text }], "isError": code != 0 && code != 1 })
}

fn tool_error(msg: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": msg }], "isError": true })
}

/// Answer one JSON-RPC message; `None` for a notification, which gets no reply.
fn handle(msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => json!({
            "protocolVersion": params.get("protocolVersion").and_then(|v| v.as_str()).unwrap_or(PROTOCOL),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "zest", "version": env!("CARGO_PKG_VERSION") },
            "instructions": "Use the `zest` tool before grep/find/Read for any structural code question. Start an unfamiliar repo with [\"grove\",\"map\"]; name a symbol to get its board; [\"guide\"] prints the full brief."
        }),
        "ping" => json!({}),
        "tools/list" => tools(),
        "tools/call" => {
            let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
            if name != "zest" {
                return Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32602, "message": format!("unknown tool `{}`", name) } }));
            }
            call(params.get("arguments").unwrap_or(&Value::Null))
        }
        _ => return Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("method not found: {}", method) } })),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Serve newline-delimited JSON-RPC on stdin/stdout until stdin closes.
pub fn serve() -> i32 {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&msg),
            Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("parse error: {}", e) } })),
        };
        if let Some(r) = reply {
            if writeln!(stdout, "{}", r).and_then(|_| stdout.flush()).is_err() {
                break;
            }
        }
    }
    0
}
