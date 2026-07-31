//! Tests for the reasoning layer — the DECIDE hints. Pure functions of Facts, so no
//! pith/rind needed. These pin the fact→action rules that make the board useful.

use magnus::{decide, render, Facts};

fn base() -> Facts {
    Facts {
        name: "foo".into(),
        in_code: true,
        site: "a.c:1".into(),
        sig: "void foo(void)".into(),
        tested: true,
        blast: 2,
        ..Default::default()
    }
}

fn hints(f: &Facts) -> String {
    decide(f).join("\n")
}

#[test]
fn not_found_anywhere_flags_hallucination() {
    let f = Facts { name: "ghost".into(), in_code: false, runtime_found: false, ..Default::default() };
    let h = hints(&f);
    assert!(h.contains("NOT FOUND"));
    assert!(h.to_lowercase().contains("hallucinat"));
    assert_eq!(decide(&f).len(), 1, "nothing else is trustworthy");
}

#[test]
fn homonym_definitions_warn_on_board_and_in_hints() {
    // >1 def of the same name = the graph merges callers/calls/blast across all of them.
    // The board must warn and DECIDE must caveat it, so the agent disambiguates instead
    // of trusting a merged relational fact.
    let mut f = base();
    f.homonyms = 5;
    f.blast = 3;
    let h = hints(&f);
    assert!(h.contains("5 definitions share the name"), "homonym hint: {}", h);
    assert!(render(&f).contains("HOMONYM"), "HOMONYM board line");
    // a unique symbol says nothing about homonyms
    let mut u = base();
    u.homonyms = 1;
    assert!(!hints(&u).contains("definitions share"), "no homonym noise for a unique name");
    assert!(!render(&u).contains("HOMONYM"));
}

#[test]
fn coupled_files_produce_a_hint() {
    let mut f = base();
    f.coupled = vec!["parser.c (80%)".into(), "lexer.h (60%)".into()];
    let h = hints(&f);
    assert!(h.contains("usually changes WITH") && h.contains("parser.c"), "coupling hint: {}", h);
    // and it renders on the board
    assert!(render(&f).contains("COUPLED"), "COUPLED line");
}

#[test]
fn linked_runtime_failure_leads() {
    let mut f = base();
    f.runtime_found = true;
    f.runtime_linked = true; // repo builds/ships this unit → the match is trustworthy
    f.runtime_state = "FAILED".into();
    f.runtime_reason = "start limit hit".into();
    let h = hints(&f);
    assert!(h.contains("RUNTIME FAILED"));
    assert!(h.contains("not code") || h.contains("RUNTIME"));
}

#[test]
fn unlinked_runtime_is_demoted_not_dominant() {
    // A code symbol that shares a name with an unrelated systemd unit (the `shadow` bug).
    let mut f = base();
    f.exact_sym = true;
    f.sym_kind = "field".into();
    f.in_code = false; // a field, not a callable def
    f.runtime_found = true;
    f.runtime_linked = false; // repo declares no such binary/unit → homonym
    f.runtime_state = "INACTIVE".into();
    f.runtime_reason = "dead".into();
    let h = hints(&f);
    assert!(!h.contains("RUNTIME INACTIVE"), "unlinked runtime must NOT lead: {}", h);
    assert!(h.to_lowercase().contains("homonym") || h.to_lowercase().contains("collision"));
}

#[test]
fn near_miss_is_not_called_hallucination() {
    // Query missed the exact name but real neighbours exist → suggest, never accuse.
    let f = Facts {
        name: "blur".into(),
        in_code: false,
        exact_sym: false,
        related: vec!["blur_layer".into(), "blur_optimized".into()],
        grep_hits: 12,
        ..Default::default()
    };
    let h = hints(&f);
    assert!(!h.to_lowercase().contains("hallucinat"), "near-miss must not accuse: {}", h);
    assert!(h.contains("blur_layer"), "must surface the neighbours: {}", h);
}

#[test]
fn field_symbol_steers_away_from_callers() {
    let mut f = base();
    f.in_code = false;
    f.exact_sym = true;
    f.sym_kind = "field".into();
    let h = hints(&f);
    assert!(h.contains("writes") || h.contains("refs"), "field → writes/refs, not callers: {}", h);
}

#[test]
fn high_blast_recommends_apply_check() {
    let mut f = base();
    f.blast = 12;
    assert!(hints(&f).contains("apply"));
    assert!(hints(&f).contains("--check"));
}

#[test]
fn untested_recommends_verify() {
    let mut f = base();
    f.tested = false;
    assert!(hints(&f).to_lowercase().contains("verify"));
}

#[test]
fn dispatch_warns_callers_incomplete() {
    let mut f = base();
    f.dispatch_sites = 3;
    let h = hints(&f);
    assert!(h.contains("callback"));
    assert!(h.contains("INCOMPLETE") || h.contains("dispatch"));
}

#[test]
fn recent_change_points_at_the_commit() {
    let mut f = base();
    f.last_change = "abc123 2026-07-25 fix: something".into();
    assert!(hints(&f).contains("abc123"));
    assert!(hints(&f).to_lowercase().contains("regression"));
}

#[test]
fn board_renders_all_sections() {
    let mut f = base();
    f.calls = vec!["bar".into(), "baz".into()];
    f.callers = vec!["main (m.c:9)".into()];
    let out = render(&f);
    assert!(out.contains("MAGNUS · foo"));
    assert!(out.contains("CODE"));
    assert!(out.contains("CALLS"));
    assert!(out.contains("BLAST"));
    assert!(out.contains("DECIDE"));
}
