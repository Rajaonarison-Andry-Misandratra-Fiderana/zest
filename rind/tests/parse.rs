//! Unit tests for the pure systemctl-show parser — no live system needed. Blobs are
//! trimmed `systemctl show <unit>` output.

use rind::probe::{parse_systemctl_show, State};

#[test]
fn running_unit() {
    let blob = "LoadState=loaded\nActiveState=active\nSubState=running\nResult=success\n\
                ExecMainPID=229\nExecMainStatus=0\nNRestarts=0\nStateChangeTimestamp=Fri 2026-07-24 21:03:26 MSK\n";
    let r = parse_systemctl_show("journald", blob).expect("loaded unit");
    assert_eq!(r.state, State::Running);
    assert_eq!(r.pid, Some(229));
    assert!(r.reason.contains("running"));
    assert_eq!(r.state.exit_code(), 0);
}

#[test]
fn failed_start_limit_carries_reason_and_exit() {
    let blob = "LoadState=loaded\nActiveState=failed\nSubState=failed\nResult=start-limit-hit\n\
                ExecMainPID=0\nExecMainStatus=1\nNRestarts=5\n";
    let r = parse_systemctl_show("lemond", blob).expect("loaded unit");
    assert_eq!(r.state, State::Failed);
    assert_eq!(r.restarts, Some(5));
    assert_eq!(r.exit_status, Some(1));
    assert!(r.reason.contains("start limit"), "reason: {}", r.reason);
    assert!(r.reason.contains("exit 1"), "reason: {}", r.reason);
    assert_eq!(r.state.exit_code(), 1);
    assert_eq!(r.pid, None, "pid 0 should be treated as none");
}

#[test]
fn inactive_unit() {
    let blob = "LoadState=loaded\nActiveState=inactive\nSubState=dead\nResult=success\n";
    let r = parse_systemctl_show("x", blob).expect("loaded");
    assert_eq!(r.state, State::Inactive);
    assert_eq!(r.state.exit_code(), 1);
}

#[test]
fn not_found_unit_returns_none() {
    // LoadState=not-found → caller should fall back to a process probe.
    let blob = "LoadState=not-found\nActiveState=inactive\nSubState=dead\n";
    assert!(parse_systemctl_show("nope", blob).is_none());
}

#[test]
fn json_and_text_render() {
    let blob = "LoadState=loaded\nActiveState=failed\nSubState=failed\nResult=exit-code\nExecMainStatus=203\nNRestarts=2\n";
    let mut r = parse_systemctl_show("svc", blob).unwrap();
    r.errors.push("segfault at 0x0".into());
    let text = rind::render_text(&r, 5);
    assert!(text.contains("svc: FAILED"));
    assert!(text.contains("exit 203") || text.contains("exit=203"));
    assert!(text.contains("segfault"));
    let json = rind::render_json(&r);
    assert!(json.contains("\"state\":\"FAILED\""));
    assert!(json.contains("\"restarts\":2"));
}
