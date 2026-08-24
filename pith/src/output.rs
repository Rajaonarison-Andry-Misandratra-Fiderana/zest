//! The output contract: rank, cap to budget, emit. One verbatim line per hit;
//! truncation is always announced ("+N more"), never silent — an agent must be able
//! to trust that what it didn't see, it was told about.

use crate::model::{Hit, Opts};
use std::collections::BTreeMap;
use std::io::Write;

/// Rank hits: cluster by file (files with more hits first, then path A→Z), and
/// within a file by kind-weight then line. Keeps related results together and the
/// most relevant kind on top.
fn rank(hits: &mut [Hit]) {
    let mut per_file: BTreeMap<String, usize> = BTreeMap::new();
    for h in hits.iter() {
        *per_file.entry(h.path.clone()).or_insert(0) += 1;
    }
    hits.sort_by(|a, b| {
        let ca = per_file[&a.path];
        let cb = per_file[&b.path];
        cb.cmp(&ca)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.kind.weight().cmp(&b.kind.weight()))
            .then_with(|| a.rank.cmp(&b.rank))
            .then_with(|| a.line.cmp(&b.line))
    });
}

/// Emit results per the contract. Returns the process exit code: 0 = hits, 1 = none.
pub fn emit(mut hits: Vec<Hit>, opts: &Opts, src_files: usize) -> i32 {
    // Dedup identical (path,line) — e.g. two captures on one line.
    hits.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)).then(a.col.cmp(&b.col)));
    hits.dedup_by(|a, b| a.path == b.path && a.line == b.line);

    if hits.is_empty() {
        // Report WHERE we searched: pith only walks under the current directory, so a
        // 0-result from the wrong cwd (target dir is a sibling, not a descendant) is a
        // real trap. Naming the root makes it diagnosable instead of silent.
        let root = std::env::current_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| ".".into());
        eprintln!("pith: no match (searched {} files under {})", src_files, root);
        return 1;
    }

    if opts.count {
        println!("{}", hits.len());
        return 0;
    }

    if opts.values {
        return emit_values(&hits);
    }

    rank(&mut hits);
    let total = hits.len();
    let shown = total.min(opts.budget);
    let out = std::io::stdout();
    let mut w = out.lock();

    if opts.json {
        for h in hits.iter().take(shown) {
            let _ = writeln!(
                w,
                r#"{{"path":{p},"line":{l},"col":{c},"kind":"{k}","text":{t}{e}}}"#,
                p = jstr(&h.path),
                l = h.line,
                c = h.col,
                k = h.kind.tag(),
                t = jstr(&h.text),
                e = h
                    .extra
                    .as_ref()
                    .map(|x| format!(r#","extra":{}"#, jstr(x)))
                    .unwrap_or_default(),
            );
        }
        if total > shown {
            let _ = writeln!(w, r#"{{"more":{}}}"#, total - shown);
        }
        return 0;
    }

    // text mode
    let mut last_file = "";
    for h in hits.iter().take(shown) {
        if h.kind.is_block() {
            // `show`: a line-numbered body. Print a header then the block verbatim.
            let _ = writeln!(w, "\n{}:{}:", h.path, h.line);
            let _ = write!(w, "{}", h.text);
            continue;
        }
        if opts.context == 0 {
            // one dense line per hit
            let extra = h.extra.as_ref().map(|e| format!("  [{}]", e)).unwrap_or_default();
            let _ = writeln!(w, "{}:{}: {}{}", h.path, h.line, h.text, extra);
        } else {
            if h.path != last_file {
                let _ = writeln!(w, "\n{}:", h.path);
                last_file = &h.path;
            }
            print_context(&mut w, h, opts.context);
        }
    }
    if total > shown {
        let _ = writeln!(w, "… +{} more (raise --budget)", total - shown);
    }
    0
}

/// `writes --values`: the distinct set of source lines that mutate the symbol,
/// collapsed with a count — a fast "what does this ever get set to" answer.
fn emit_values(hits: &[Hit]) -> i32 {
    let mut seen: BTreeMap<&str, (usize, &Hit)> = BTreeMap::new();
    for h in hits {
        let e = seen.entry(h.text.as_str()).or_insert((0, h));
        e.0 += 1;
    }
    let mut rows: Vec<_> = seen.into_iter().collect();
    rows.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
    for (txt, (n, h)) in rows {
        println!("{:>3}×  {}  ({}:{})", n, txt, h.path, h.line);
    }
    0
}

fn print_context(w: &mut impl Write, h: &Hit, ctx: usize) {
    // Re-read the file to pull surrounding lines verbatim.
    let content = match std::fs::read_to_string(&h.path) {
        Ok(c) => c,
        Err(_) => {
            let _ = writeln!(w, "{}: {}", h.line, h.text);
            return;
        }
    };
    let lines: Vec<&str> = content.lines().collect();
    let lo = h.line.saturating_sub(ctx + 1);
    let hi = (h.line + ctx).min(lines.len());
    for (i, l) in lines.iter().enumerate().take(hi).skip(lo) {
        let marker = if i + 1 == h.line { ">" } else { " " };
        let _ = writeln!(w, "{} {:>5}: {}", marker, i + 1, l);
    }
}

/// Minimal JSON string escaper (enough for paths + source lines).
pub fn jstr(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => {}
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}
