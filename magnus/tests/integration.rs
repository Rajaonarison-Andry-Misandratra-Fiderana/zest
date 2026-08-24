//! End-to-end: spawn the real magnus binary in a temp git+C repo. It shells out to the
//! installed `pith` (and `rind`), so this validates that magnus's text-parsing tracks
//! pith's ACTUAL output — the robustness net against format drift. Skips gracefully if
//! pith isn't installed on PATH.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn pith_available() -> bool {
    Command::new("pith").arg("--help").output().map(|o| o.status.success()).unwrap_or(false)
}

/// A private repo per test. Sharing one directory made the two tests race: both call
/// `remove_dir_all` and re-init while the other is mid-`git`, so a parallel run failed
/// intermittently on whichever lost.
fn repo(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("magnus_it_{}", tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("m.c"), "int add(int a,int b){return a+b;}\nint main(void){return add(1,2);}\n").unwrap();
    for a in [&["init", "-q"][..], &["config", "user.email", "t@t"], &["config", "user.name", "t"], &["add", "-A"], &["commit", "-qm", "i"]] {
        Command::new("git").current_dir(&d).args(a).output().unwrap();
    }
    d
}

#[test]
fn magnus_board_reflects_real_pith_output() {
    if !pith_available() {
        eprintln!("skipping: pith not on PATH");
        return;
    }
    let d = repo("board");
    let out = Command::new(env!("CARGO_BIN_EXE_magnus"))
        .current_dir(&d)
        .args(["add", "--no-runtime"])
        .output()
        .unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("MAGNUS · add"), "board header: {}", s);
    assert!(s.contains("CODE"), "code section: {}", s);
    assert!(s.contains("m.c:1"), "site parsed from brief: {}", s);
    assert!(s.contains("CALLERS") && s.contains("main"), "caller parsed: {}", s);
    assert!(s.contains("DECIDE"), "decide section: {}", s);
    // add() has no test → the untested hint must fire (proves impact/tested parsed)
    assert!(s.to_lowercase().contains("verify"), "untested hint: {}", s);
}

#[test]
fn magnus_flags_hallucinated_name() {
    if !pith_available() {
        return;
    }
    let d = repo("hallucinated");
    let out = Command::new(env!("CARGO_BIN_EXE_magnus"))
        .current_dir(&d)
        .args(["nonexistent_symbol_xyz", "--no-runtime"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "not-found → exit 1");
    assert!(String::from_utf8_lossy(&out.stdout).to_lowercase().contains("hallucinat"));
}
