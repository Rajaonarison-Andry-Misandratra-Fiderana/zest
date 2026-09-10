//! rind CLI — thin shim over `rind::cli::run`, the same entry point the unified
//! `zest` multiplexer dispatches to for `zest rind …`.

fn main() {
    // No SIGPIPE dance here: rind has no dependencies by design, its output is a single
    // line, and `zest rind …` goes through zest's own entry point, which does restore it.
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(rind::cli::run(&args));
}
