//! rind CLI — thin shim over `rind::cli::run`, the same entry point the unified
//! `zest` multiplexer dispatches to for `zest rind …`.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(rind::cli::run(&args));
}
