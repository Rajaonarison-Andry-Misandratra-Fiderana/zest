//! magnus CLI — thin shim over `magnus::cli::run`, the same entry point the unified
//! `zest` multiplexer dispatches to for `zest magnus …`. `magnus <name>` prints the
//! decision board for a symbol (or service): aggregated pith + rind facts plus the
//! DECIDE hints that turn facts into the next move. One read, then act.

fn main() {
    pith::restore_sigpipe();
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(magnus::cli::run(&args));
}
