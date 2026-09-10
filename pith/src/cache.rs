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
pub type Entry = (
    Vec<(String, usize)>,
    Vec<(String, String, usize)>,
    Vec<String>,
    Vec<String>,
    Vec<String>,
);

/// Deterministic content hash (std DefaultHasher is fixed-seed → stable across runs).
pub fn content_hash(src: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    src.hash(&mut h);
    h.finish()
}

/// Cache file for the current working directory (repos don't collide).
fn cache_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    let dir = base.join("pith");
    std::fs::create_dir_all(&dir).ok()?;
    let cwd = std::env::current_dir().ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    cwd.hash(&mut h);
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
    let mut cur: Option<(u64, Entry)> = None;
    for line in data.lines() {
        let mut it = line.split(' ');
        match it.next() {
            Some("H") => {
                if let Some((h, e)) = cur.take() {
                    m.insert(h, e);
                }
                cur = it.next().and_then(|s| u64::from_str_radix(s, 16).ok()).map(|hs| (hs, (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new())));
            }
            Some("D") => {
                if let Some((_, e)) = cur.as_mut() {
                    let name = it.next().unwrap_or("");
                    let ln = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                    if !name.is_empty() {
                        e.0.push((name.to_string(), ln));
                    }
                }
            }
            Some("E") => {
                if let Some((_, e)) = cur.as_mut() {
                    let caller = it.next().unwrap_or("");
                    let callee = it.next().unwrap_or("");
                    let ln = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                    if !caller.is_empty() && !callee.is_empty() {
                        e.1.push((caller.to_string(), callee.to_string(), ln));
                    }
                }
            }
            Some("V") => {
                if let Some((_, e)) = cur.as_mut() {
                    let id = it.next().unwrap_or("");
                    if !id.is_empty() {
                        e.2.push(id.to_string());
                    }
                }
            }
            Some("X") => {
                if let Some((_, e)) = cur.as_mut() {
                    let name = it.next().unwrap_or("");
                    if !name.is_empty() {
                        e.3.push(name.to_string());
                    }
                }
            }
            Some("T") => {
                if let Some((_, e)) = cur.as_mut() {
                    let name = it.next().unwrap_or("");
                    if !name.is_empty() {
                        e.4.push(name.to_string());
                    }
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
    let mut out = String::new();
    for (h, (defs, edges, value_ids, exported, tests)) in entries {
        out.push_str(&format!("H {:016x}\n", h));
        for (n, l) in defs {
            out.push_str(&format!("D {} {}\n", n, l));
        }
        for (a, b, l) in edges {
            out.push_str(&format!("E {} {} {}\n", a, b, l));
        }
        for id in value_ids {
            out.push_str(&format!("V {}\n", id));
        }
        for name in exported {
            out.push_str(&format!("X {}\n", name));
        }
        for name in tests {
            out.push_str(&format!("T {}\n", name));
        }
    }
    let tmp = p.with_extension("tmp");
    if std::fs::write(&tmp, out).is_ok() {
        let _ = std::fs::rename(&tmp, &p);
    }
}
