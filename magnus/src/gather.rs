//! The only impure layer: run pith + rind and parse their text into Facts. Kept thin
//! so the board/hint logic stays a pure function of Facts (testable offline).

use crate::Facts;
use std::process::Command;

fn sh(cmd: &str, args: &[&str]) -> String {
    Command::new(cmd)
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

pub fn gather(name: &str, with_runtime: bool) -> Facts {
    let mut f = Facts { name: name.to_string(), ..Default::default() };

    // Run every probe concurrently — magnus's wall time is the slowest single tool
    // (brief), not the sum of four. Each is an independent subprocess.
    let n = name.to_string();
    let (n1, n2, n3, n5) = (n.clone(), n.clone(), n.clone(), n.clone());
    let (n6, n7) = (n.clone(), n.clone());
    let t_brief = std::thread::spawn(move || sh("pith", &["brief", &n1]));
    let t_hist = std::thread::spawn(move || sh("pith", &["history", &n2]));
    let t_disp = std::thread::spawn(move || sh("pith", &["dispatch", &n3, "--count"]));
    let t_reach = std::thread::spawn(move || sh("pith", &["reachable", &n5]));
    // Broad symbol index + literal text count — the false-negative backstop. These let
    // the board tell "hallucinated" apart from "real field / near-miss / config key".
    let t_sym = std::thread::spawn(move || sh("pith", &["symbols", &n6]));
    let t_grep = std::thread::spawn(move || sh("pith", &["grep", &n7, "--count"]));
    let t_rind = if with_runtime {
        let n4 = n.clone();
        Some(std::thread::spawn(move || sh("rind", &["why", &n4])))
    } else {
        None
    };

    parse_brief(&t_brief.join().unwrap_or_default(), &mut f);
    parse_history(&t_hist.join().unwrap_or_default(), &mut f);
    f.dispatch_sites = t_disp.join().unwrap_or_default().trim().parse().unwrap_or(0);
    parse_symbols(&t_sym.join().unwrap_or_default(), name, &mut f);
    f.grep_hits = t_grep.join().unwrap_or_default().trim().parse().unwrap_or(0);
    let reach = t_reach.join().unwrap_or_default();
    f.reachable = if reach.starts_with("REACHABLE") {
        Some(true)
    } else if reach.starts_with("UNREACHABLE") {
        Some(false)
    } else {
        None // not defined / unknown
    };
    if let Some(t) = t_rind {
        parse_rind(&t.join().unwrap_or_default(), &mut f);
        if f.runtime_found {
            f.runtime_linked = repo_declares(name);
        }
    }
    f
}

/// Parse `pith symbols` ("name\tkind\tpath:line") into the exact-symbol + near-miss
/// fields. An EXACT name match that `brief` missed (a field/macro/enum) is recorded as a
/// real symbol with its kind; every other match is a near-miss suggestion.
fn parse_symbols(out: &str, name: &str, f: &mut Facts) {
    for l in out.lines() {
        let mut it = l.split('\t');
        let nm = it.next().unwrap_or("").trim();
        if nm.is_empty() || nm.starts_with('…') {
            continue;
        }
        let kind = it.next().unwrap_or("").trim();
        let site = it.next().unwrap_or("").trim();
        if nm == name {
            f.exact_sym = true;
            if f.sym_kind.is_empty() {
                f.sym_kind = kind.to_string();
            }
            if f.site.is_empty() && !site.is_empty() {
                f.site = site.to_string();
            }
        } else if !f.related.contains(&nm.to_string()) {
            f.related.push(nm.to_string());
        }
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

/// Parse `pith brief` text into the code fields.
fn parse_brief(out: &str, f: &mut Facts) {
    let mut lines = out.lines();
    let first = match lines.next() {
        Some(l) if !l.trim().is_empty() => l,
        _ => return,
    };
    f.in_code = true;
    // "name  (path:line)"
    if let (Some(a), Some(b)) = (first.find('('), first.rfind(')')) {
        f.site = first[a + 1..b].to_string();
    }
    for l in out.lines() {
        let t = l.trim_start();
        if let Some(rest) = t.strip_prefix("sig") {
            let rest = rest.trim();
            if let Some((sig, doc)) = rest.split_once("   — ") {
                f.sig = sig.trim().to_string();
                f.doc = doc.trim().trim_start_matches("/*").trim().to_string();
            } else {
                f.sig = rest.to_string();
            }
        } else if let Some(rest) = t.strip_prefix("calls") {
            f.calls = rest.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        } else if t.starts_with("callers") {
            // "callers(N) a (x:1), b (y:2)"  or  "callers (none direct)"
            if let Some(idx) = t.find(')') {
                f.callers = t[idx + 1..]
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty() && !s.contains("none"))
                    .collect();
            }
        } else if let Some(rest) = t.strip_prefix("impact") {
            let rest = rest.trim();
            f.blast = first_int(rest);
            f.depth = rest.split("depth").nth(1).map(first_int).unwrap_or(0);
            f.tested = !rest.contains("NO ");
        }
    }
}

fn parse_history(out: &str, f: &mut Facts) {
    for l in out.lines() {
        if l.starts_with("  ") {
            f.last_change = l.trim().to_string();
            return;
        }
    }
}

/// Parse `rind why` text: "name: STATE — reason".
fn parse_rind(out: &str, f: &mut Facts) {
    let line = match out.lines().next() {
        Some(l) => l,
        None => return,
    };
    if let Some((_, rest)) = line.split_once(": ") {
        let (state, reason) = rest.split_once(" — ").unwrap_or((rest, ""));
        f.runtime_state = state.trim().to_string();
        f.runtime_reason = reason.trim().to_string();
        f.runtime_found = f.runtime_state != "NOT-FOUND";
    }
}

fn first_int(s: &str) -> usize {
    let mut n = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            n.push(c);
        } else if !n.is_empty() {
            break;
        }
    }
    n.parse().unwrap_or(0)
}
