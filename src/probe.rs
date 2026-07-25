//! Runtime probing: turn systemd / /proc / journal state into one deterministic
//! Report. The parsing is pure (testable without a live system); the gathering shells
//! out. No LLM, no guessing — facts in, verdict out.

use std::collections::HashMap;
use std::process::Command;

#[derive(Debug, PartialEq, Eq)]
pub enum State {
    Running,   // up and healthy
    Failed,    // crashed / non-zero exit / start-limit
    Inactive,  // stopped, not failed
    NotFound,  // no such unit or process
}

impl State {
    pub fn tag(&self) -> &'static str {
        match self {
            State::Running => "RUNNING",
            State::Failed => "FAILED",
            State::Inactive => "INACTIVE",
            State::NotFound => "NOT-FOUND",
        }
    }
    /// Process exit code: 0 healthy, 1 problem, 2 not found.
    pub fn exit_code(&self) -> i32 {
        match self {
            State::Running => 0,
            State::Failed | State::Inactive => 1,
            State::NotFound => 2,
        }
    }
}

#[derive(Debug)]
pub struct Report {
    pub name: String,
    pub kind: &'static str, // "systemd" | "process" | "unknown"
    pub state: State,
    pub reason: String,
    pub pid: Option<u32>,
    pub exit_status: Option<i32>,
    pub restarts: Option<u32>,
    pub since: Option<String>,
    pub errors: Vec<String>, // recent log lines (capped)
}

impl Report {
    fn not_found(name: &str) -> Report {
        Report {
            name: name.into(),
            kind: "unknown",
            state: State::NotFound,
            reason: "no such systemd unit or running process".into(),
            pid: None,
            exit_status: None,
            restarts: None,
            since: None,
            errors: Vec::new(),
        }
    }
}

/// Parse `systemctl show <unit>` key=value output into a Report. Returns None when the
/// unit does not exist (LoadState=not-found), so the caller can fall back to /proc.
pub fn parse_systemctl_show(name: &str, text: &str) -> Option<Report> {
    let kv: HashMap<&str, &str> = text
        .lines()
        .filter_map(|l| l.split_once('='))
        .collect();

    let load = kv.get("LoadState").copied().unwrap_or("");
    if load == "not-found" || load.is_empty() {
        return None;
    }

    let active = kv.get("ActiveState").copied().unwrap_or("unknown");
    let sub = kv.get("SubState").copied().unwrap_or("");
    let result = kv.get("Result").copied().unwrap_or("success");
    let exit_status = kv.get("ExecMainStatus").and_then(|s| s.parse::<i32>().ok());
    let restarts = kv.get("NRestarts").and_then(|s| s.parse::<u32>().ok());
    let pid = kv.get("ExecMainPID").and_then(|s| s.parse::<u32>().ok()).filter(|p| *p != 0);
    let since = kv
        .get("StateChangeTimestamp")
        .or_else(|| kv.get("ActiveEnterTimestamp"))
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    let state = match active {
        "active" | "activating" | "reloading" => State::Running,
        "failed" => State::Failed,
        _ => State::Inactive,
    };

    // Reason: a non-success Result is the crisp cause (start-limit-hit, exit-code,
    // oom-kill, timeout, signal…); otherwise the SubState (running / dead / exited).
    let reason = if result != "success" {
        let base = result.replace('-', " ");
        match exit_status {
            Some(code) if code != 0 => format!("{} (exit {})", base, code),
            _ => base,
        }
    } else if active == "active" {
        format!("{} ({})", active, sub)
    } else {
        format!("{}{}", active, if sub.is_empty() { String::new() } else { format!(" ({})", sub) })
    };

    Some(Report {
        name: name.into(),
        kind: "systemd",
        state,
        reason,
        pid,
        exit_status,
        restarts,
        since,
        errors: Vec::new(),
    })
}

/// Full gather: systemd first (if present), else a /proc process scan. Attaches recent
/// journal errors when a unit isn't healthy.
pub fn gather(name: &str, log_lines: usize) -> Report {
    if std::path::Path::new("/run/systemd/system").exists() {
        if let Some(mut r) = systemd_probe(name) {
            if r.state != State::Running {
                r.errors = journal_errors(name, log_lines);
            }
            return r;
        }
    }
    process_probe(name).unwrap_or_else(|| Report::not_found(name))
}

fn systemd_probe(name: &str) -> Option<Report> {
    let out = Command::new("systemctl").args(["show", name, "--no-pager"]).output().ok()?;
    if !out.status.success() && out.stdout.is_empty() {
        return None;
    }
    parse_systemctl_show(name, &String::from_utf8_lossy(&out.stdout))
}

/// Recent warning+ log lines for a unit (deterministic, capped, newest last).
fn journal_errors(name: &str, lines: usize) -> Vec<String> {
    let out = Command::new("journalctl")
        .args(["-u", name, "-p", "warning", "-n", &lines.to_string(), "--no-pager", "-q", "-o", "cat"])
        .output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.to_string())
            .collect(),
        _ => Vec::new(),
    }
}

/// Find a running process BY EXECUTABLE NAME — its `comm` or the basename of argv[0].
/// Deliberately NOT a loose cmdline substring match: that would match any shell whose
/// command line merely mentions the name (e.g. the very command invoking rind). The
/// probe also excludes its own process.
fn process_probe(name: &str) -> Option<Report> {
    let self_pid = std::process::id();
    let mut best: Option<(u32, String)> = None;
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let pid: u32 = match entry.file_name().to_str().and_then(|s| s.parse().ok()) {
            Some(p) => p,
            None => continue,
        };
        if pid == self_pid {
            continue;
        }
        let comm = std::fs::read_to_string(format!("/proc/{}/comm", pid)).unwrap_or_default();
        let comm = comm.trim();
        let cmdline = std::fs::read_to_string(format!("/proc/{}/cmdline", pid)).unwrap_or_default();
        let argv0 = cmdline.split('\0').next().unwrap_or("");
        let argv0_base = argv0.rsplit('/').next().unwrap_or(argv0);
        // Exact executable-name match on comm or argv[0]'s basename.
        if comm == name || argv0_base == name {
            let readable = cmdline.replace('\0', " ").trim().to_string();
            best = Some((pid, readable));
            break;
        }
    }
    let (pid, cmdline) = best?;
    Some(Report {
        name: name.into(),
        kind: "process",
        state: State::Running,
        reason: if cmdline.is_empty() { "running".into() } else { format!("running: {}", truncate(&cmdline, 80)) },
        pid: Some(pid),
        exit_status: None,
        restarts: None,
        since: None,
        errors: Vec::new(),
    })
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n).collect::<String>())
    } else {
        s.to_string()
    }
}
