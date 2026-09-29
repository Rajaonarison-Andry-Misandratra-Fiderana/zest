//! On-disk parse cache for the call graph. Keyed by CONTENT HASH, so it can never go
//! stale: identical bytes → identical extraction, different bytes → different key →
//! re-parse. No mtime, no daemon, no invalidation logic. Entirely best-effort — every
//! I/O error or corrupt line is ignored and the file is simply re-parsed, so the cache
//! is a pure speedup and never a correctness dependency.
//!
//! Stored per file: its definitions (name, line) and its call edges (caller, callee,
//! line) — all content-derived. `is_test` is NOT stored (it depends on the file path,
//! applied fresh at merge time).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

/// Per-file cache entry: definitions (name, line), call edges (caller, callee, line),
/// value_ids — distinct identifiers used as a VALUE not a call (`&f`, `.notify = f`,
/// `cb(f)`); the ones that name a function are reachability roots (callbacks) — and
/// exported names: symbols an explicit-visibility language marks as public API
/// (`pub fn` in Rust, `export …` in JS/TS), which are reachability roots too — a library
/// has no `main`, so its public surface is where reachability starts.
/// …and the definitions carrying a TEST annotation (`#[test]`, `@Test`, `[Fact]`), which
/// the path-based `is_test_context` cannot see: a Rust `mod tests` lives inside an
/// ordinary `src/` file, so its tests read as unreachable production code.
#[derive(Clone, Default)]
pub struct Entry {
    /// (name, line, container — the type/module it is defined in, "" at top level)
    pub defs: Vec<(String, usize, String)>,
    /// (caller, callee, line, hints — what the call site says about which definition it
    /// means, see `resolve`)
    pub edges: Vec<(String, String, usize, Vec<String>)>,
    pub value_ids: Vec<String>,
    pub exported: Vec<String>,
    pub tests: Vec<String>,
    /// File-wide weak hints (`#include "x.h"`, glob imports), used only when a call's own
    /// hints decide nothing.
    pub weak: Vec<String>,
    /// (definition line, the build condition it sits behind — `#[cfg(unix)]`, `#ifdef
    /// X`, `//go:build linux`). Such a definition can be dead in THIS build and live in
    /// another, so `dead` flags it instead of asserting it.
    pub guards: Vec<(usize, String)>,
}

/// Deterministic content hash (std DefaultHasher is fixed-seed → stable across runs).
pub fn content_hash(src: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    src.hash(&mut h);
    h.finish()
}

/// Cache file for the current project (repos don't collide).
fn cache_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    let dir = base.join("pith");
    std::fs::create_dir_all(&dir).ok()?;
    // Keyed by the PROJECT, which is what every walk covers: keyed by the cwd, a query
    // from `src/` started cold with a cache of its own for the very same files.
    let root = std::env::current_dir().ok()?.join(crate::walk::project_root());
    let root = root.canonicalize().unwrap_or(root);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    root.hash(&mut h);
    // The extractor's version is part of the name: content-keying alone would happily
    // serve an entry produced by an older, less complete extractor. See EXTRACTOR_VERSION.
    Some(dir.join(format!("graph{}-{:016x}.cache", crate::query::EXTRACTOR_VERSION, h.finish())))
}

/// Load the cache (empty on any error — never fails the caller).
pub fn load() -> HashMap<u64, Entry> {
    let mut m = HashMap::new();
    let p = match cache_path() {
        Some(p) => p,
        None => return m,
    };
    let data = match std::fs::read_to_string(&p) {
        Ok(d) => d,
        Err(_) => return m,
    };
    // A list field is written as `-` when empty, so a line always has the same arity.
    let list = |s: Option<&str>| -> Vec<String> {
        match s {
            None | Some("-") | Some("") => Vec::new(),
            Some(s) => s.split(',').map(str::to_string).collect(),
        }
    };
    let mut cur: Option<(u64, Entry)> = None;
    for line in data.lines() {
        let mut it = line.split(' ');
        let tag = it.next();
        if tag == Some("H") {
            if let Some((h, e)) = cur.take() {
                m.insert(h, e);
            }
            cur = it.next().and_then(|s| u64::from_str_radix(s, 16).ok()).map(|hs| (hs, Entry::default()));
            continue;
        }
        let e = match cur.as_mut() {
            Some((_, e)) => e,
            None => continue,
        };
        let a = it.next().unwrap_or("");
        if a.is_empty() {
            continue;
        }
        match tag {
            Some("D") => {
                let ln = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let c = it.next().filter(|s| *s != "-").unwrap_or("");
                e.defs.push((a.to_string(), ln, c.to_string()));
            }
            Some("E") => {
                let callee = it.next().unwrap_or("");
                let ln = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                if !callee.is_empty() {
                    e.edges.push((a.to_string(), callee.to_string(), ln, list(it.next())));
                }
            }
            Some("V") => e.value_ids.push(a.to_string()),
            Some("X") => e.exported.push(a.to_string()),
            Some("T") => e.tests.push(a.to_string()),
            Some("W") => e.weak = list(Some(a)),
            Some("G") => {
                if let Ok(ln) = a.parse() {
                    e.guards.push((ln, it.collect::<Vec<_>>().join(" ")));
                }
            }
            _ => {}
        }
    }
    if let Some((h, e)) = cur.take() {
        m.insert(h, e);
    }
    m
}

/// Persist the cache (best-effort; write to a temp then rename so a concurrent reader
/// never sees a half-written file). Names are identifiers → no spaces to escape.
pub fn save(entries: &HashMap<u64, Entry>) {
    let p = match cache_path() {
        Some(p) => p,
        None => return,
    };
    let list = |v: &[String]| if v.is_empty() { "-".to_string() } else { v.join(",") };
    let mut out = String::new();
    for (h, e) in entries {
        out.push_str(&format!("H {:016x}\n", h));
        for (n, l, c) in &e.defs {
            out.push_str(&format!("D {} {} {}\n", n, l, if c.is_empty() { "-" } else { c }));
        }
        for (a, b, l, hints) in &e.edges {
            out.push_str(&format!("E {} {} {} {}\n", a, b, l, list(hints)));
        }
        for id in &e.value_ids {
            out.push_str(&format!("V {}\n", id));
        }
        for name in &e.exported {
            out.push_str(&format!("X {}\n", name));
        }
        for name in &e.tests {
            out.push_str(&format!("T {}\n", name));
        }
        for (l, g) in &e.guards {
            out.push_str(&format!("G {} {}\n", l, g));
        }
        if !e.weak.is_empty() {
            out.push_str(&format!("W {}\n", list(&e.weak)));
        }
    }
    let tmp = p.with_extension("tmp");
    if std::fs::write(&tmp, out).is_ok() {
        let _ = std::fs::rename(&tmp, &p);
    }
}
